//! Optional hosting of the static Web app bundle (`dist/`) on the same address as the sync API.
//!
//! Serving both from one origin lets every device open a single URL and sign in to the same
//! server without cross-origin or mixed-content problems. Only files inside the configured
//! directory are readable: traversal, hidden files, and symlinks that leave it are rejected.

use std::path::{Component, Path, PathBuf};

use axum::extract::{Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};

use crate::app::AppState;

/// Upper bound for a single served asset (the release WebAssembly module is far smaller).
const MAX_ASSET_BYTES: u64 = 256 * 1024 * 1024;
const MAX_PATH_BYTES: usize = 1024;

fn content_type(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "wasm" => "application/wasm",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "txt" | "md" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn hex_value(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn percent_decode(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hi = hex_value(*bytes.get(i + 1)?)?;
            let lo = hex_value(*bytes.get(i + 2)?)?;
            out.push(hi * 16 + lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Maps a request path onto a relative file path, or `None` when it could escape the bundle.
fn relative_asset_path(uri_path: &str) -> Option<PathBuf> {
    if uri_path.len() > MAX_PATH_BYTES {
        return None;
    }
    let decoded = percent_decode(uri_path)?;
    if decoded.contains('\\') || decoded.contains('\0') {
        return None;
    }
    let mut rel = PathBuf::new();
    for segment in decoded.split('/').filter(|s| !s.is_empty()) {
        if segment.starts_with('.') || segment.contains(':') {
            return None;
        }
        let mut components = Path::new(segment).components();
        match (components.next(), components.next()) {
            (Some(Component::Normal(part)), None) => rel.push(part),
            _ => return None,
        }
    }
    Some(rel)
}

/// Resolves the file to serve: exact files, `index.html` for folders, and the app shell for
/// extension-less paths so client-side routes still load.
fn resolve_asset(root: &Path, rel: &Path) -> Option<PathBuf> {
    let root = root.canonicalize().ok()?;
    let mut candidate = root.join(rel);
    if candidate.is_dir() {
        candidate = candidate.join("index.html");
    } else if !candidate.exists() && rel.extension().is_none() {
        candidate = root.join("index.html");
    }
    let resolved = candidate.canonicalize().ok()?;
    (resolved.starts_with(&root) && resolved.is_file()).then_some(resolved)
}

fn read_asset(path: &Path) -> Option<Vec<u8>> {
    let len = std::fs::metadata(path).ok()?.len();
    if len > MAX_ASSET_BYTES {
        return None;
    }
    std::fs::read(path).ok()
}

/// Fallback handler serving the Web app bundle for any non-API GET/HEAD request.
pub async fn serve_web_asset(State(state): State<AppState>, req: Request) -> Response {
    let Some(root) = state.config.web_dir.clone() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let method = req.method().clone();
    if method != Method::GET && method != Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let path = req.uri().path();
    if path.starts_with("/api/") {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Some(rel) = relative_asset_path(path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let loaded = tokio::task::spawn_blocking(move || {
        let file = resolve_asset(&root, &rel)?;
        let bytes = read_asset(&file)?;
        Some((file, bytes))
    })
    .await
    .ok()
    .flatten();
    let Some((file, bytes)) = loaded else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let is_html = content_type(&file).starts_with("text/html");
    let mut response = if method == Method::HEAD {
        StatusCode::OK.into_response()
    } else {
        bytes.into_response()
    };
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(content_type(&file)),
    );
    // The app shell must always be revalidated so devices pick up a redeployed bundle;
    // hashed assets can be cached briefly.
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(if is_html {
            "no-cache"
        } else {
            "public, max-age=3600"
        }),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn bundle() -> TempDir {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let base = std::env::temp_dir().join(format!(
            "papercraft-web-assets-{}-{nanos}",
            std::process::id()
        ));
        let dist = base.join("dist");
        std::fs::create_dir_all(dist.join("assets")).unwrap();
        std::fs::write(dist.join("index.html"), "<html>app</html>").unwrap();
        std::fs::write(dist.join("papercraft-web_bg.wasm"), b"\0asm").unwrap();
        std::fs::write(dist.join("assets").join("icon.svg"), "<svg/>").unwrap();
        std::fs::write(base.join("secret.txt"), "outside").unwrap();
        TempDir(base)
    }

    #[test]
    fn rejects_traversal_hidden_and_encoded_escapes() {
        for bad in [
            "/../secret.txt",
            "/assets/../../secret.txt",
            "/%2e%2e/secret.txt",
            "/.git/config",
            "/a\\..\\b",
            "/C:/Windows",
            "/%zz",
            "/%00",
        ] {
            assert!(relative_asset_path(bad).is_none(), "{bad} must be rejected");
        }
        assert_eq!(
            relative_asset_path("/assets/icon.svg").unwrap(),
            PathBuf::from("assets/icon.svg")
        );
        assert_eq!(relative_asset_path("/").unwrap(), PathBuf::new());
    }

    #[test]
    fn serves_files_index_and_app_shell_only_inside_the_bundle() {
        let tmp = bundle();
        let root = tmp.0.join("dist");
        let index = resolve_asset(&root, Path::new("")).unwrap();
        assert!(index.ends_with("index.html"));
        let wasm = resolve_asset(&root, Path::new("papercraft-web_bg.wasm")).unwrap();
        assert_eq!(content_type(&wasm), "application/wasm");
        assert!(
            resolve_asset(&root, Path::new("library/notes"))
                .is_some_and(|p| p.ends_with("index.html"))
        );
        assert!(resolve_asset(&root, Path::new("missing.js")).is_none());
        assert!(resolve_asset(&root, Path::new("../secret.txt")).is_none());
    }
}
