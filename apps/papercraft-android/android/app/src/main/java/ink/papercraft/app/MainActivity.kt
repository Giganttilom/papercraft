package ink.papercraft.app

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.hardware.input.InputManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.CancellationSignal
import android.os.ParcelFileDescriptor
import android.print.PageRange
import android.print.PrintAttributes
import android.print.PrintDocumentAdapter
import android.print.PrintDocumentInfo
import android.print.PrintManager
import android.provider.OpenableColumns
import android.text.InputType
import android.view.Display
import android.view.InputDevice
import android.view.MotionEvent
import android.view.View
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import androidx.activity.OnBackPressedCallback
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import com.google.androidgamesdk.GameActivity
import com.google.androidgamesdk.gametextinput.State
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import kotlin.math.max
import kotlin.math.min

class MainActivity : GameActivity() {

    companion object {
        // Files passed to Rust in memory; matches MAX_IMPORTED_FILE_BYTES in papercraft-tablet.
        private const val MAX_READ_BYTES = 128 * 1024 * 1024
        // Zipped notebooks and folder exports are copied to app cache and opened by path,
        // so they never sit in the Java heap. Matches MAX_FOLDER_ARCHIVE_BYTES in the engine.
        private const val MAX_STAGED_ARCHIVE_BYTES = 1L shl 30
        private const val STAGED_ARCHIVE_SPACE_MARGIN = 32L * 1024 * 1024
        private const val STALE_STAGED_IMPORT_MS = 6L * 60 * 60 * 1000
        // Same name as STAGED_IMPORT_DIR in crates/ui-egui/src/notebook_import.rs, which
        // deletes each staged copy once it has been read.
        private const val STAGED_IMPORT_DIR = "papercraft-staged-imports"
        private const val ACTION_HISTORICAL_MOVE = -2
        private const val IME_SESSION_FLAG_PASSWORD = 1
        private const val IME_SESSION_FLAG_MULTILINE = 2
        private const val KEY_PENDING_SAVE_PATH = "papercraft_pending_save_path"
        private const val PENDING_EXPORT_PREFIX = "pending_export_"

        init {
            System.loadLibrary("papercraft_android")
        }
    }

    private class UnsupportedExternalFileException(displayName: String) : IllegalArgumentException(
        "Unsupported file \"$displayName\". PaperCraft opens .pcraft, .pcraftpkg, .pdf, and zipped notebook or folder exports.",
    )

    @Volatile
    private var rustBridgeReady: Boolean = false

    @Volatile
    private var activityDestroyed: Boolean = false

    @Volatile
    private var pendingExternalUri: Uri? = null

    private val fileIoExecutor: ExecutorService = Executors.newSingleThreadExecutor()

    @Volatile
    private var activeImeSessionGen: Long = 0L

    private var suppressTextInputCallback: Boolean = false
    private var imeEditorInfoInitialized: Boolean = false
    private var lastImeInputType: Int = 0
    private var lastImeActionId: Int = 0
    private var lastImeOptions: Int = 0

    @Volatile
    private var pendingSavePath: String? = null

    @Volatile
    private var smallestScreenWidthDp: Int = 0

    @Volatile
    private var fullscreenEnabled: Boolean = false

    private var lastInsetsDp: FloatArray = floatArrayOf(0f, 0f, 0f, 0f, 0f)
    private var insetsSentToNative: Boolean = false
    private val contentOrigin: IntArray = IntArray(2)
    private var pendingDocumentExtensions: Set<String> = emptySet()

    private lateinit var openDocLauncher: ActivityResultLauncher<Array<String>>
    private lateinit var pickImageLauncher: ActivityResultLauncher<PickVisualMediaRequest>
    private lateinit var createDocLauncher: ActivityResultLauncher<String>

    private val inputListener = object : InputManager.InputDeviceListener {
        override fun onInputDeviceAdded(deviceId: Int) = dispatchStylusDeviceInventory()
        override fun onInputDeviceRemoved(deviceId: Int) = dispatchStylusDeviceInventory()
        override fun onInputDeviceChanged(deviceId: Int) = dispatchStylusDeviceInventory()
    }

    private external fun nativeOnStylusSample(
        xPx: Float,
        yPx: Float,
        pressure: Float,
        tiltRad: Float,
        orientationRad: Float,
        distance: Float,
        pointerId: Int,
        action: Int,
        toolType: Int,
        buttonState: Int,
        flags: Int,
        pointerCount: Int,
        eventTimeMs: Long,
    )

    private external fun nativeOnInputReset()

    private external fun nativeOnInsetsChanged(
        top: Float,
        bottom: Float,
        left: Float,
        right: Float,
        imeBottom: Float,
    )

    private external fun nativeOnDisplayMetricsChanged(smallestScreenWidthDp: Int)

    private external fun nativeOnBackPressed()

    private external fun nativeOnLifecycleFlush()

    private external fun nativeOnFileOpened(name: String, bytes: ByteArray)

    private external fun nativeOnExternalFileOpened(name: String, bytes: ByteArray)

    private external fun nativeOnFileResult(cancelled: Boolean, message: String)

    private external fun nativeOnFileStaging(name: String)

    private external fun nativeOnFileStaged(path: String, external: Boolean)

    private external fun nativeOnStylusDevicesChanged(summaryCsv: String)

    private external fun nativeOnTextInputState(
        sessionGen: Long,
        text: String,
        selectionStart: Int,
        selectionEnd: Int,
        dismissed: Boolean,
    )

    private external fun nativeOnEditorAction(sessionGen: Long, action: Int)

    override fun onCreate(savedInstanceState: Bundle?) {
        WindowCompat.setDecorFitsSystemWindows(window, false)
        registerActivityResultLaunchers()
        smallestScreenWidthDp = resolveSmallestScreenWidthDp(resources.configuration)
        super.onCreate(savedInstanceState)

        ViewCompat.setOnApplyWindowInsetsListener(window.decorView) { _, windowInsets ->
            val sysBars = windowInsets.getInsets(
                WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout(),
            )
            val ime = windowInsets.getInsets(WindowInsetsCompat.Type.ime())
            val density = max(resources.displayMetrics.density, 1.0f)
            val topDp = sysBars.top / density
            val bottomDp = max(sysBars.bottom, ime.bottom) / density
            val leftDp = sysBars.left / density
            val rightDp = sysBars.right / density
            val imeDp = ime.bottom / density
            val changed = !insetsSentToNative ||
                kotlin.math.abs(topDp - lastInsetsDp[0]) > 0.01f ||
                kotlin.math.abs(bottomDp - lastInsetsDp[1]) > 0.01f ||
                kotlin.math.abs(leftDp - lastInsetsDp[2]) > 0.01f ||
                kotlin.math.abs(rightDp - lastInsetsDp[3]) > 0.01f ||
                kotlin.math.abs(imeDp - lastInsetsDp[4]) > 0.01f
            lastInsetsDp = floatArrayOf(topDp, bottomDp, leftDp, rightDp, imeDp)
            if (rustBridgeReady && changed) {
                insetsSentToNative = true
                safeNativeCall {
                    nativeOnInsetsChanged(topDp, bottomDp, leftDp, rightDp, imeDp)
                }
            }
            windowInsets
        }

        onBackPressedDispatcher.addCallback(
            this,
            object : OnBackPressedCallback(true) {
                override fun handleOnBackPressed() {
                    if (rustBridgeReady) {
                        safeNativeCall { nativeOnBackPressed() }
                    }
                }
            },
        )

        val im = getSystemService(Context.INPUT_SERVICE) as? InputManager
        im?.registerInputDeviceListener(inputListener, null)

        requestMaxRefreshRate()
        enableUnbufferedStylusDispatch()
        if (savedInstanceState == null) {
            queueIncomingIntent(intent)
            sweepStalePendingExports()
            sweepStaleStagedImports()
        } else {
            pendingSavePath = savedInstanceState.getString(KEY_PENDING_SAVE_PATH)
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        val path = pendingSavePath
        if (path != null) {
            outState.putString(KEY_PENDING_SAVE_PATH, path)
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        queueIncomingIntent(intent)
    }

    override fun onResume() {
        super.onResume()
        requestMaxRefreshRate()
        enableUnbufferedStylusDispatch()
        if (fullscreenEnabled) {
            applyFullscreenState()
        }
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) {
            requestMaxRefreshRate()
            if (fullscreenEnabled) {
                applyFullscreenState()
            }
        } else if (rustBridgeReady) {
            safeNativeCall { nativeOnInputReset() }
        }
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        smallestScreenWidthDp = resolveSmallestScreenWidthDp(newConfig)
        if (rustBridgeReady) {
            safeNativeCall { nativeOnDisplayMetricsChanged(smallestScreenWidthDp) }
        }
        requestMaxRefreshRate()
    }

    override fun onDestroy() {
        activityDestroyed = true
        pendingExternalUri = null
        val im = getSystemService(Context.INPUT_SERVICE) as? InputManager
        im?.unregisterInputDeviceListener(inputListener)
        val pendingPath = pendingSavePath
        if (!isChangingConfigurations) {
            pendingSavePath = null
            if (pendingPath != null) {
                try {
                    File(pendingPath).delete()
                } catch (_: Throwable) {
                }
            }
        }
        fileIoExecutor.shutdown()
        try {
            if (!fileIoExecutor.awaitTermination(500, TimeUnit.MILLISECONDS)) {
                fileIoExecutor.shutdownNow()
            }
        } catch (_: InterruptedException) {
            Thread.currentThread().interrupt()
            fileIoExecutor.shutdownNow()
        }
        super.onDestroy()
    }

    override fun onPause() {
        if (rustBridgeReady) {
            safeNativeCall {
                nativeOnInputReset()
                nativeOnLifecycleFlush()
            }
        }
        super.onPause()
    }

    override fun onStop() {
        if (rustBridgeReady) {
            safeNativeCall { nativeOnLifecycleFlush() }
        }
        super.onStop()
    }

    override fun dispatchTouchEvent(ev: MotionEvent): Boolean {
        maybeRequestUnbufferedDispatch(ev)
        if (rustBridgeReady) {
            forwardMotionEvent(ev)
        }
        return super.dispatchTouchEvent(ev)
    }

    override fun dispatchGenericMotionEvent(ev: MotionEvent): Boolean {
        maybeRequestUnbufferedDispatch(ev)
        if (rustBridgeReady) {
            forwardMotionEvent(ev)
        }
        return super.dispatchGenericMotionEvent(ev)
    }

    fun getSmallestScreenWidthDp(): Int {
        val current = smallestScreenWidthDp
        if (current > 0) return current
        val resolved = resolveSmallestScreenWidthDp(resources.configuration)
        smallestScreenWidthDp = resolved
        return resolved
    }

    private fun resolveSmallestScreenWidthDp(config: Configuration): Int {
        if (config.smallestScreenWidthDp > 0 &&
            config.smallestScreenWidthDp != Configuration.SMALLEST_SCREEN_WIDTH_DP_UNDEFINED
        ) {
            return config.smallestScreenWidthDp
        }
        val dm = resources.displayMetrics
        val density = max(dm.density, 1.0f)
        return (min(dm.widthPixels, dm.heightPixels) / density).toInt()
    }

    fun onRustBridgeReady() {
        rustBridgeReady = true
        smallestScreenWidthDp = resolveSmallestScreenWidthDp(resources.configuration)
        val deferredUri = pendingExternalUri
        pendingExternalUri = null
        if (deferredUri != null) {
            dispatchExternalUri(deferredUri)
        }
        runOnUiThread {
            val ins = lastInsetsDp
            insetsSentToNative = true
            safeNativeCall {
                nativeOnInsetsChanged(ins[0], ins[1], ins[2], ins[3], ins[4])
                nativeOnDisplayMetricsChanged(smallestScreenWidthDp)
            }
            dispatchStylusDeviceInventory()
            ViewCompat.requestApplyInsets(window.decorView)
        }
    }

    fun setFullscreen(enabled: Boolean) {
        fullscreenEnabled = enabled
        runOnUiThread {
            applyFullscreenState()
        }
    }

    private fun applyFullscreenState() {
        try {
            val controller = WindowCompat.getInsetsController(window, window.decorView)
            if (fullscreenEnabled) {
                controller.systemBarsBehavior =
                    WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                controller.hide(WindowInsetsCompat.Type.systemBars())
            } else {
                controller.show(WindowInsetsCompat.Type.systemBars())
            }
            ViewCompat.requestApplyInsets(window.decorView)
        } catch (_: Throwable) {
        }
    }

    fun openDocumentPicker(mimeTypesCsv: String, extensionsCsv: String) {
        val mimes = mimeTypesCsv
            .split(',')
            .map { it.trim() }
            .filter { it.isNotEmpty() }
            .toTypedArray()
            .ifEmpty { arrayOf("*/*") }
        pendingDocumentExtensions = extensionsCsv
            .split(',')
            .map { it.trim().lowercase().removePrefix(".") }
            .filter { it.isNotEmpty() }
            .toSet()
        runOnUiThread {
            try {
                openDocLauncher.launch(mimes)
            } catch (t: Throwable) {
                if (rustBridgeReady) {
                    safeNativeCall {
                        nativeOnFileResult(false, "Error: Failed to open file picker (${t.message ?: "unknown"})")
                    }
                }
            }
        }
    }

    fun openImagePicker() {
        pendingDocumentExtensions = emptySet()
        runOnUiThread {
            try {
                pickImageLauncher.launch(
                    PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly),
                )
            } catch (t: Throwable) {
                if (rustBridgeReady) {
                    safeNativeCall {
                        nativeOnFileResult(false, "Error: Failed to open image picker (${t.message ?: "unknown"})")
                    }
                }
            }
        }
    }

    private fun sweepStalePendingExports() {
        if (activityDestroyed) return
        try {
            fileIoExecutor.execute {
                val files = cacheDir.listFiles() ?: return@execute
                for (f in files) {
                    if (f.isFile && f.name.startsWith(PENDING_EXPORT_PREFIX) && f.name.endsWith(".bin")) {
                        try {
                            f.delete()
                        } catch (_: Throwable) {
                        }
                    }
                }
            }
        } catch (_: Throwable) {
        }
    }

    private fun deleteStagedExportQuietly(path: String?) {
        if (path == null) return
        try {
            fileIoExecutor.execute {
                try {
                    File(path).delete()
                } catch (_: Throwable) {
                }
            }
        } catch (_: Throwable) {
            try {
                File(path).delete()
            } catch (_: Throwable) {
            }
        }
    }

    fun saveDocumentBytes(_mimeType: String, suggestedName: String, bytes: ByteArray) {
        if (activityDestroyed) return
        val nameHint = suggestedName.ifBlank { "Quick_Notes" }
        try {
            fileIoExecutor.execute {
                var stagedFile: File? = null
                try {
                    val file = File(cacheDir, "${PENDING_EXPORT_PREFIX}${System.nanoTime()}.bin")
                    stagedFile = file
                    FileOutputStream(file).use { out ->
                        out.write(bytes)
                        out.flush()
                    }
                    val prev = pendingSavePath
                    pendingSavePath = file.absolutePath
                    if (prev != null && prev != file.absolutePath) {
                        try {
                            File(prev).delete()
                        } catch (_: Throwable) {
                        }
                    }
                    runOnUiThread {
                        if (activityDestroyed) {
                            val unclaimed = pendingSavePath
                            if (unclaimed == file.absolutePath) {
                                pendingSavePath = null
                            }
                            deleteStagedExportQuietly(file.absolutePath)
                            return@runOnUiThread
                        }
                        try {
                            createDocLauncher.launch(nameHint)
                        } catch (t: Throwable) {
                            if (pendingSavePath == file.absolutePath) {
                                pendingSavePath = null
                            }
                            deleteStagedExportQuietly(file.absolutePath)
                            if (rustBridgeReady) {
                                safeNativeCall {
                                    nativeOnFileResult(false, "Error: Failed to start export (${t.message ?: "unknown"})")
                                }
                            }
                        }
                    }
                } catch (t: Throwable) {
                    stagedFile?.let { f ->
                        try {
                            f.delete()
                        } catch (_: Throwable) {
                        }
                    }
                    if (!activityDestroyed && rustBridgeReady) {
                        safeNativeCall {
                            nativeOnFileResult(false, "Error: Failed to stage export (${t.message ?: "I/O error"})")
                        }
                    }
                }
            }
        } catch (t: Throwable) {
            if (!activityDestroyed && rustBridgeReady) {
                safeNativeCall {
                    nativeOnFileResult(false, "Error: Failed to start export (${t.message ?: "executor error"})")
                }
            }
        }
    }

    fun printPdfBytes(
        jobName: String,
        pdfBytes: ByteArray,
        pageCount: Int,
        defaultLandscape: Boolean,
    ) {
        val safeName = jobName.ifBlank { "PaperCraft Notebook" }
        val safePages = pageCount.coerceAtLeast(1)
        runOnUiThread {
            try {
                val printManager = getSystemService(Context.PRINT_SERVICE) as? PrintManager
                if (printManager == null) {
                    if (rustBridgeReady) {
                        safeNativeCall {
                            nativeOnFileResult(false, "Error: Android Print Service is unavailable on this device.")
                        }
                    }
                    return@runOnUiThread
                }
                val attrs = PrintAttributes.Builder()
                    .setMediaSize(
                        if (defaultLandscape) {
                            PrintAttributes.MediaSize.UNKNOWN_LANDSCAPE
                        } else {
                            PrintAttributes.MediaSize.UNKNOWN_PORTRAIT
                        },
                    )
                    .build()
                printManager.print(
                    safeName,
                    PdfBytesPrintDocumentAdapter(safeName, pdfBytes, safePages),
                    attrs,
                )
            } catch (t: Throwable) {
                if (rustBridgeReady) {
                    safeNativeCall {
                        nativeOnFileResult(
                            false,
                            "Error: Failed to start print (${t.message ?: "unknown"})",
                        )
                    }
                }
            }
        }
    }

    fun openExternalUrl(url: String) {
        runOnUiThread {
            try {
                val intent = Intent(Intent.ACTION_VIEW, Uri.parse(url)).apply {
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                }
                startActivity(intent)
            } catch (_: Throwable) {
            }
        }
    }

    fun readClipboardText(): String? {
        return try {
            val cm = getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager ?: return null
            val clip = cm.primaryClip ?: return null
            if (clip.itemCount <= 0) return null
            clip.getItemAt(0).coerceToText(this)?.toString()
        } catch (_: Throwable) {
            null
        }
    }

    fun writeClipboardText(text: String) {
        runOnUiThread {
            try {
                val cm = getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager ?: return@runOnUiThread
                cm.setPrimaryClip(ClipData.newPlainText("PaperCraft", text))
            } catch (_: Throwable) {
            }
        }
    }

    override fun stateChanged(newState: State?, dismissed: Boolean) {
        if (newState != null) {
            super.stateChanged(newState, dismissed)
        }
        if (!suppressTextInputCallback && rustBridgeReady && newState != null) {
            safeNativeCall {
                nativeOnTextInputState(
                    activeImeSessionGen,
                    newState.text ?: "",
                    newState.selectionStart,
                    newState.selectionEnd,
                    dismissed,
                )
            }
        }
    }

    override fun onEditorAction(action: Int) {
        super.onEditorAction(action)
        if (!suppressTextInputCallback && rustBridgeReady) {
            safeNativeCall {
                nativeOnEditorAction(activeImeSessionGen, action)
            }
        }
    }

    fun syncTextInputSession(
        sessionGen: Long,
        text: String,
        selectionStartUtf16: Int,
        selectionEndUtf16: Int,
        flags: Int,
    ) {
        val isPassword = (flags and IME_SESSION_FLAG_PASSWORD) != 0
        val isMultiline = (flags and IME_SESSION_FLAG_MULTILINE) != 0
        runOnUiThread {
            activeImeSessionGen = sessionGen
            val inputType = when {
                isPassword -> InputType.TYPE_CLASS_TEXT or
                    InputType.TYPE_TEXT_VARIATION_PASSWORD or
                    InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
                isMultiline -> InputType.TYPE_CLASS_TEXT or
                    InputType.TYPE_TEXT_FLAG_MULTI_LINE or
                    InputType.TYPE_TEXT_FLAG_CAP_SENTENCES
                else -> InputType.TYPE_CLASS_TEXT
            }
            val actionId = if (isMultiline) {
                EditorInfo.IME_ACTION_NONE
            } else {
                EditorInfo.IME_ACTION_DONE
            }
            val imeOptions = EditorInfo.IME_FLAG_NO_FULLSCREEN or
                EditorInfo.IME_FLAG_NO_EXTRACT_UI or
                (if (isMultiline) EditorInfo.IME_FLAG_NO_ENTER_ACTION else 0)
            val len = text.length
            val clampedStart = selectionStartUtf16.coerceIn(0, len)
            val clampedEnd = selectionEndUtf16.coerceIn(0, len)
            val wasInitialized = imeEditorInfoInitialized
            val editorInfoChanged = !imeEditorInfoInitialized ||
                inputType != lastImeInputType ||
                actionId != lastImeActionId ||
                imeOptions != lastImeOptions
            suppressTextInputCallback = true
            try {
                if (editorInfoChanged) {
                    setImeEditorInfoFields(inputType, actionId, imeOptions)
                    imeEditorInfoInitialized = true
                    lastImeInputType = inputType
                    lastImeActionId = actionId
                    lastImeOptions = imeOptions
                }
                setTextInputState(State(text, clampedStart, clampedEnd, -1, -1))
                if (wasInitialized && editorInfoChanged && lastInsetsDp[4] > 0.5f) {
                    val imm = getSystemService(Context.INPUT_METHOD_SERVICE) as? InputMethodManager
                    currentFocus?.let { imm?.restartInput(it) }
                }
            } catch (_: Throwable) {
            } finally {
                suppressTextInputCallback = false
            }
        }
    }

    private fun registerActivityResultLaunchers() {
        openDocLauncher = registerForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
            if (uri == null) {
                if (rustBridgeReady) {
                    safeNativeCall { nativeOnFileResult(true, "") }
                }
                return@registerForActivityResult
            }
            handlePickedUri(uri)
        }

        pickImageLauncher = registerForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
            if (uri == null) {
                if (rustBridgeReady) {
                    safeNativeCall { nativeOnFileResult(true, "") }
                }
                return@registerForActivityResult
            }
            handlePickedUri(uri)
        }

        createDocLauncher =
            registerForActivityResult(ActivityResultContracts.CreateDocument("*/*")) { uri ->
                val stagedPath = pendingSavePath
                pendingSavePath = null
                if (uri == null || stagedPath == null) {
                    deleteStagedExportQuietly(stagedPath)
                    if (rustBridgeReady) {
                        safeNativeCall { nativeOnFileResult(true, "") }
                    }
                    return@registerForActivityResult
                }
                if (activityDestroyed) {
                    try {
                        File(stagedPath).delete()
                    } catch (_: Throwable) {
                    }
                    return@registerForActivityResult
                }
                try {
                    fileIoExecutor.execute {
                        val stagedFile = File(stagedPath)
                        try {
                            FileInputStream(stagedFile).use { input ->
                                contentResolver.openOutputStream(uri)?.use { output ->
                                    val buffer = ByteArray(64 * 1024)
                                    while (true) {
                                        val read = input.read(buffer)
                                        if (read <= 0) break
                                        output.write(buffer, 0, read)
                                    }
                                    output.flush()
                                } ?: throw IllegalStateException("Output stream unavailable")
                            }
                            val name = queryDisplayName(uri) ?: "file"
                            if (!activityDestroyed && rustBridgeReady) {
                                safeNativeCall { nativeOnFileResult(false, "Saved $name.") }
                            }
                        } catch (t: Throwable) {
                            if (!activityDestroyed && rustBridgeReady) {
                                safeNativeCall {
                                    nativeOnFileResult(false, "Error: Could not write file (${t.message ?: "I/O error"})")
                                }
                            }
                        } finally {
                            try {
                                stagedFile.delete()
                            } catch (_: Throwable) {
                            }
                        }
                    }
                } catch (t: Throwable) {
                    try {
                        File(stagedPath).delete()
                    } catch (_: Throwable) {
                    }
                    if (!activityDestroyed && rustBridgeReady) {
                        safeNativeCall {
                            nativeOnFileResult(false, "Error: Could not write file (${t.message ?: "executor error"})")
                        }
                    }
                }
            }
    }

    private fun queueIncomingIntent(intent: Intent?) {
        val uri = extractIncomingUri(intent) ?: return
        if (rustBridgeReady) {
            dispatchExternalUri(uri)
        } else {
            pendingExternalUri = uri
        }
    }

    private fun extractIncomingUri(intent: Intent?): Uri? {
        if (intent == null) return null
        if ((intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0) return null
        val candidate = when (intent.action) {
            Intent.ACTION_VIEW ->
                intent.data ?: intent.clipData?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.uri
            Intent.ACTION_SEND -> {
                val streamUri = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
                } else {
                    @Suppress("DEPRECATION")
                    intent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM)
                }
                streamUri
                    ?: intent.data
                    ?: intent.clipData?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.uri
            }
            else -> null
        } ?: return null
        val scheme = candidate.scheme?.lowercase() ?: return null
        return if (scheme == "content" || scheme == "file") candidate else null
    }

    private fun dispatchExternalUri(uri: Uri) {
        if (activityDestroyed) return
        try {
            fileIoExecutor.execute {
                readAndForwardUri(uri, emptySet(), isExternalOpen = true)
            }
        } catch (t: Throwable) {
            if (!activityDestroyed && rustBridgeReady) {
                safeNativeCall {
                    nativeOnFileResult(false, "Error: Could not open file (${t.message ?: "executor error"})")
                }
            }
        }
    }

    private fun handlePickedUri(uri: Uri) {
        val expectedExtensions = pendingDocumentExtensions
        pendingDocumentExtensions = emptySet()
        if (activityDestroyed) return
        try {
            fileIoExecutor.execute {
                readAndForwardUri(uri, expectedExtensions, isExternalOpen = false)
            }
        } catch (t: Throwable) {
            if (!activityDestroyed && rustBridgeReady) {
                safeNativeCall {
                    nativeOnFileResult(false, "Error: Could not open file (${t.message ?: "executor error"})")
                }
            }
        }
    }

    private fun readAndForwardUri(
        uri: Uri,
        expectedExtensions: Set<String>,
        isExternalOpen: Boolean,
    ) {
        if (activityDestroyed) return
        val name = resolveUriDisplayName(uri)
        if (expectedExtensions.isNotEmpty()) {
            val ext = name.substringAfterLast('.', "").lowercase()
            if (ext.isNotEmpty() && !expectedExtensions.contains(ext)) {
                if (!activityDestroyed && rustBridgeReady) {
                    safeNativeCall {
                        nativeOnFileResult(false, "Error: Unsupported file extension .$ext.")
                    }
                }
                return
            }
        }
        try {
            val acceptsArchives = expectedExtensions.isEmpty() ||
                expectedExtensions.contains("zip") ||
                expectedExtensions.contains("goodnotes")
            if (acceptsArchives && stageArchiveIfZip(uri, name, isExternalOpen)) return
            val bytes = readUriBytesBounded(uri, validateExternalHeader = isExternalOpen, displayName = name)
            if (!activityDestroyed && rustBridgeReady) {
                safeNativeCall {
                    if (isExternalOpen) {
                        nativeOnExternalFileOpened(name, bytes)
                    } else {
                        nativeOnFileOpened(name, bytes)
                    }
                }
            }
        } catch (t: UnsupportedExternalFileException) {
            if (!activityDestroyed && rustBridgeReady) {
                safeNativeCall {
                    nativeOnFileResult(false, "Error: ${t.message}")
                }
            }
        } catch (t: Throwable) {
            if (!activityDestroyed && rustBridgeReady) {
                safeNativeCall {
                    nativeOnFileResult(false, "Error: Could not read file (${t.message ?: "I/O error"})")
                }
            }
        }
    }

    /**
     * Copies a ZIP-based notebook archive into app cache in small chunks and hands Rust its
     * path, so large folder exports never have to fit in the Java heap. Returns false (with
     * nothing read beyond the header) when the file is not a ZIP archive.
     */
    private fun stageArchiveIfZip(uri: Uri, displayName: String, isExternalOpen: Boolean): Boolean {
        val stream = contentResolver.openInputStream(uri)
            ?: throw IllegalStateException("Input stream unavailable")
        stream.use { input ->
            val head = ByteArray(4)
            var filled = 0
            while (filled < head.size) {
                val n = input.read(head, filled, head.size - filled)
                if (n <= 0) break
                filled += n
            }
            val isZip = filled == 4 &&
                head[0] == 'P'.code.toByte() &&
                head[1] == 'K'.code.toByte() &&
                head[2] == 3.toByte() &&
                head[3] == 4.toByte()
            if (!isZip) return false
            val size = knownUriSize(uri)
            if (size > MAX_STAGED_ARCHIVE_BYTES) {
                throw IllegalStateException("File exceeds the 1 GB import limit")
            }
            val dir = File(File(cacheDir, STAGED_IMPORT_DIR), "${System.currentTimeMillis()}-${System.nanoTime()}")
            if (!dir.mkdirs()) throw IllegalStateException("Could not prepare app storage")
            try {
                if (size > 0 && dir.usableSpace < size + STAGED_ARCHIVE_SPACE_MARGIN) {
                    throw IllegalStateException("Not enough free storage to import this file")
                }
                if (!activityDestroyed && rustBridgeReady) {
                    safeNativeCall { nativeOnFileStaging(displayName) }
                }
                val target = File(dir, stagedFileName(displayName))
                FileOutputStream(target).use { out ->
                    out.write(head, 0, filled)
                    var total = filled.toLong()
                    val buf = ByteArray(256 * 1024)
                    while (true) {
                        if (activityDestroyed) throw IllegalStateException("Import interrupted")
                        val n = input.read(buf)
                        if (n <= 0) break
                        total += n
                        if (total > MAX_STAGED_ARCHIVE_BYTES) {
                            throw IllegalStateException("File exceeds the 1 GB import limit")
                        }
                        out.write(buf, 0, n)
                    }
                }
                if (activityDestroyed || !rustBridgeReady) {
                    dir.deleteRecursively()
                    return true
                }
                safeNativeCall { nativeOnFileStaged(target.absolutePath, isExternalOpen) }
                return true
            } catch (t: Throwable) {
                dir.deleteRecursively()
                throw t
            }
        }
    }

    /** Keeps the original name (shown in the import summary) as a safe single path segment. */
    private fun stagedFileName(displayName: String): String {
        val cleaned = displayName
            .map { c -> if (c.isISOControl() || c in "/\\:*?\"<>|") '_' else c }
            .joinToString("")
            .trim()
            .trimStart('.')
            .take(120)
            .ifEmpty { "Imported notebooks" }
        val ext = cleaned.substringAfterLast('.', "").lowercase()
        return if (ext == "zip" || ext == "goodnotes") cleaned else "$cleaned.zip"
    }

    /** Removes staged archives left behind by an import that never finished. */
    private fun sweepStaleStagedImports() {
        try {
            fileIoExecutor.execute {
                val root = File(cacheDir, STAGED_IMPORT_DIR)
                val cutoff = System.currentTimeMillis() - STALE_STAGED_IMPORT_MS
                root.listFiles()?.forEach { dir ->
                    if (dir.lastModified() < cutoff) dir.deleteRecursively()
                }
            }
        } catch (_: Throwable) {
        }
    }

    private fun resolveUriDisplayName(uri: Uri): String {
        val queried = queryDisplayName(uri)?.trim()?.takeIf { it.isNotEmpty() }
        if (queried != null) return queried
        val lastSeg = uri.lastPathSegment?.substringAfterLast('/')?.trim()?.takeIf { it.isNotEmpty() }
        return lastSeg ?: "document"
    }

    private fun queryDisplayName(uri: Uri): String? {
        return try {
            contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
                ?.use { cursor ->
                    if (cursor.moveToFirst()) {
                        val idx = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                        if (idx >= 0) cursor.getString(idx) else null
                    } else {
                        null
                    }
                }
        } catch (_: Throwable) {
            null
        }
    }

    private fun looksLikeSupportedExternalHeader(head: ByteArray, len: Int): Boolean {
        if (len <= 0) return false
        if (len >= 4) {
            val m0 = head[0].toInt() and 0xFF
            val m1 = head[1].toInt() and 0xFF
            val m2 = head[2].toInt() and 0xFF
            val m3 = head[3].toInt() and 0xFF
            val isMagic = (m0 == 'P'.code || m0 == 'N'.code) &&
                m1 == 'C'.code &&
                ((m2 == 'F'.code && m3 == 'T'.code) || (m2 == 'P'.code && m3 == 'K'.code))
            if (isMagic) return true
            if (m0 == 'P'.code && m1 == 'K'.code && m2 == 3 && m3 == 4) return true
        }
        val pdfScanLimit = min(len, 1024)
        for (i in 0..(pdfScanLimit - 5)) {
            if (head[i] == '%'.code.toByte() &&
                head[i + 1] == 'P'.code.toByte() &&
                head[i + 2] == 'D'.code.toByte() &&
                head[i + 3] == 'F'.code.toByte() &&
                head[i + 4] == '-'.code.toByte()
            ) {
                return true
            }
        }
        var idx = 0
        if (len >= 3 &&
            (head[0].toInt() and 0xFF) == 0xEF &&
            (head[1].toInt() and 0xFF) == 0xBB &&
            (head[2].toInt() and 0xFF) == 0xBF
        ) {
            idx = 3
        }
        while (idx < len) {
            val b = head[idx].toInt() and 0xFF
            if (b == 0x20 || b == 0x09 || b == 0x0A || b == 0x0D) {
                idx++
            } else {
                return b == '{'.code
            }
        }
        return false
    }

    private fun knownUriSize(uri: Uri): Long {
        return try {
            contentResolver.openAssetFileDescriptor(uri, "r")?.use { it.length } ?: -1L
        } catch (_: Throwable) {
            -1L
        }
    }

    private fun readUriBytesBounded(
        uri: Uri,
        validateExternalHeader: Boolean,
        displayName: String,
    ): ByteArray {
        val size = knownUriSize(uri)
        if (size > MAX_READ_BYTES) {
            throw IllegalStateException("File exceeds 128 MiB limit")
        }
        // Read large files straight into one exact-size array instead of buffering twice.
        if (size in 1..MAX_READ_BYTES.toLong()) {
            val exact = ByteArray(size.toInt())
            var filled = 0
            contentResolver.openInputStream(uri)?.use { input ->
                while (filled < exact.size) {
                    val n = input.read(exact, filled, exact.size - filled)
                    if (n <= 0) break
                    filled += n
                }
                if (filled == exact.size && input.read() != -1) {
                    filled = -1
                }
            } ?: throw IllegalStateException("Input stream unavailable")
            if (filled == exact.size) {
                if (validateExternalHeader &&
                    !looksLikeSupportedExternalHeader(exact, min(exact.size, 1024))
                ) {
                    throw UnsupportedExternalFileException(displayName)
                }
                return exact
            }
        }
        val out = ByteArrayOutputStream()
        val buf = ByteArray(16 * 1024)
        contentResolver.openInputStream(uri)?.use { input ->
            var total = 0
            var headerChecked = !validateExternalHeader
            while (true) {
                val n = input.read(buf)
                if (n <= 0) break
                total += n
                if (total > MAX_READ_BYTES) {
                    throw IllegalStateException("File exceeds 128 MiB limit")
                }
                out.write(buf, 0, n)
                if (!headerChecked && total >= 1024) {
                    val head = out.toByteArray()
                    if (!looksLikeSupportedExternalHeader(head, head.size)) {
                        throw UnsupportedExternalFileException(displayName)
                    }
                    headerChecked = true
                }
            }
            if (!headerChecked) {
                val head = out.toByteArray()
                if (!looksLikeSupportedExternalHeader(head, head.size)) {
                    throw UnsupportedExternalFileException(displayName)
                }
            }
        } ?: throw IllegalStateException("Input stream unavailable")
        return out.toByteArray()
    }

    private fun isStylusToolType(toolType: Int): Boolean {
        return toolType == MotionEvent.TOOL_TYPE_STYLUS || toolType == MotionEvent.TOOL_TYPE_ERASER
    }

    private fun findPreferredPointerIndex(ev: MotionEvent): Int {
        val count = ev.pointerCount
        for (i in 0 until count) {
            if (isStylusToolType(ev.getToolType(i))) {
                return i
            }
        }
        return 0
    }

    private fun requestMaxRefreshRate() {
        try {
            val activeDisplay: Display? = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                display
            } else {
                @Suppress("DEPRECATION")
                windowManager.defaultDisplay
            }
            val displayObj = activeDisplay ?: return
            val currentMode = displayObj.mode ?: return
            var bestMode = currentMode
            for (mode in displayObj.supportedModes) {
                if (mode.physicalWidth == currentMode.physicalWidth &&
                    mode.physicalHeight == currentMode.physicalHeight &&
                    mode.refreshRate > bestMode.refreshRate
                ) {
                    bestMode = mode
                }
            }
            val attrs = window.attributes
            if (attrs.preferredDisplayModeId != bestMode.modeId ||
                attrs.preferredRefreshRate != bestMode.refreshRate
            ) {
                attrs.preferredDisplayModeId = bestMode.modeId
                attrs.preferredRefreshRate = bestMode.refreshRate
                window.attributes = attrs
            }
        } catch (_: Throwable) {
        }
    }

    private fun enableUnbufferedStylusDispatch() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return
        try {
            window.decorView.requestUnbufferedDispatch(InputDevice.SOURCE_STYLUS)
            findViewById<View>(android.R.id.content)
                ?.requestUnbufferedDispatch(InputDevice.SOURCE_STYLUS)
        } catch (_: Throwable) {
        }
    }

    private fun maybeRequestUnbufferedDispatch(ev: MotionEvent) {
        val actionMasked = ev.actionMasked
        if (actionMasked != MotionEvent.ACTION_DOWN &&
            actionMasked != MotionEvent.ACTION_POINTER_DOWN &&
            actionMasked != MotionEvent.ACTION_HOVER_ENTER
        ) {
            return
        }
        val pointerIdx = if (actionMasked == MotionEvent.ACTION_POINTER_DOWN) {
            ev.actionIndex
        } else {
            findPreferredPointerIndex(ev)
        }
        val validIndex = pointerIdx >= 0 && pointerIdx < ev.pointerCount
        val isStylus = ev.isFromSource(InputDevice.SOURCE_STYLUS) ||
            (validIndex && isStylusToolType(ev.getToolType(pointerIdx)))
        if (!isStylus) return
        try {
            window.decorView.requestUnbufferedDispatch(ev)
        } catch (_: Throwable) {
        }
    }

    private fun forwardPointerAtIndex(
        ev: MotionEvent,
        pointerIdx: Int,
        actionMasked: Int,
        originX: Float,
        originY: Float,
    ) {
        if (pointerIdx < 0 || pointerIdx >= ev.pointerCount) return

        val toolType = ev.getToolType(pointerIdx)
        val pointerId = ev.getPointerId(pointerIdx)
        val buttonState = ev.buttonState
        val flags = ev.flags
        val pointerCount = ev.pointerCount
        val isStylus = isStylusToolType(toolType)

        if (isStylus && actionMasked == MotionEvent.ACTION_MOVE) {
            val historyCount = ev.historySize
            for (h in 0 until historyCount) {
                safeNativeCall {
                    nativeOnStylusSample(
                        ev.getHistoricalX(pointerIdx, h) - originX,
                        ev.getHistoricalY(pointerIdx, h) - originY,
                        ev.getHistoricalPressure(pointerIdx, h),
                        ev.getHistoricalAxisValue(MotionEvent.AXIS_TILT, pointerIdx, h),
                        ev.getHistoricalAxisValue(MotionEvent.AXIS_ORIENTATION, pointerIdx, h),
                        ev.getHistoricalAxisValue(MotionEvent.AXIS_DISTANCE, pointerIdx, h),
                        pointerId,
                        ACTION_HISTORICAL_MOVE,
                        toolType,
                        buttonState,
                        flags,
                        pointerCount,
                        ev.getHistoricalEventTime(h),
                    )
                }
            }
        }

        safeNativeCall {
            nativeOnStylusSample(
                ev.getX(pointerIdx) - originX,
                ev.getY(pointerIdx) - originY,
                ev.getPressure(pointerIdx),
                ev.getAxisValue(MotionEvent.AXIS_TILT, pointerIdx),
                ev.getAxisValue(MotionEvent.AXIS_ORIENTATION, pointerIdx),
                ev.getAxisValue(MotionEvent.AXIS_DISTANCE, pointerIdx),
                pointerId,
                actionMasked,
                toolType,
                buttonState,
                flags,
                pointerCount,
                ev.eventTime,
            )
        }
    }

    private fun forwardMotionEvent(ev: MotionEvent) {
        var originX = 0f
        var originY = 0f
        findViewById<View>(android.R.id.content)?.let { content ->
            content.getLocationInWindow(contentOrigin)
            originX = contentOrigin[0].toFloat()
            originY = contentOrigin[1].toFloat()
        }

        val actionMasked = ev.actionMasked
        if (actionMasked == MotionEvent.ACTION_CANCEL) {
            for (idx in 0 until ev.pointerCount) {
                forwardPointerAtIndex(ev, idx, actionMasked, originX, originY)
            }
            return
        }

        val pointerIdx = when (actionMasked) {
            // Contact transitions belong to the action pointer. Preferring a hovering stylus here
            // can misattribute a finger down/up to the pen when both tool types share an event.
            MotionEvent.ACTION_DOWN,
            MotionEvent.ACTION_POINTER_DOWN,
            MotionEvent.ACTION_UP,
            MotionEvent.ACTION_POINTER_UP -> ev.actionIndex
            else -> findPreferredPointerIndex(ev)
        }
        forwardPointerAtIndex(ev, pointerIdx, actionMasked, originX, originY)
    }

    private fun dispatchStylusDeviceInventory() {
        if (!rustBridgeReady) return
        val im = getSystemService(Context.INPUT_SERVICE) as? InputManager ?: return
        val lines = StringBuilder()
        for (id in im.inputDeviceIds) {
            val dev = im.getInputDevice(id) ?: continue
            val hasStylus = (dev.sources and InputDevice.SOURCE_STYLUS) == InputDevice.SOURCE_STYLUS
            if (!hasStylus) continue
            val kind = if (Build.VERSION.SDK_INT >= 29 && dev.isExternal) {
                "external"
            } else {
                "integrated"
            }
            val cleanName = dev.name.replace('\n', ' ').replace('|', ' ').trim()
            if (cleanName.isNotEmpty()) {
                lines.append(cleanName).append('|').append(kind).append('\n')
            }
        }
        safeNativeCall { nativeOnStylusDevicesChanged(lines.toString()) }
    }

    private class PdfBytesPrintDocumentAdapter(
        private val docName: String,
        private val pdfBytes: ByteArray,
        private val pageCount: Int,
    ) : PrintDocumentAdapter() {
        override fun onLayout(
            oldAttributes: PrintAttributes?,
            newAttributes: PrintAttributes,
            cancellationSignal: CancellationSignal?,
            callback: LayoutResultCallback,
            extras: Bundle?,
        ) {
            if (cancellationSignal?.isCanceled == true) {
                callback.onLayoutCancelled()
                return
            }
            val info = PrintDocumentInfo.Builder("$docName.pdf")
                .setContentType(PrintDocumentInfo.CONTENT_TYPE_DOCUMENT)
                .setPageCount(pageCount)
                .build()
            callback.onLayoutFinished(info, true)
        }

        override fun onWrite(
            pages: Array<out PageRange>,
            destination: ParcelFileDescriptor,
            cancellationSignal: CancellationSignal?,
            callback: WriteResultCallback,
        ) {
            if (cancellationSignal?.isCanceled == true) {
                callback.onWriteCancelled()
                return
            }
            try {
                FileOutputStream(destination.fileDescriptor).use { out ->
                    var offset = 0
                    val chunkSize = 16 * 1024
                    while (offset < pdfBytes.size) {
                        if (cancellationSignal?.isCanceled == true) {
                            callback.onWriteCancelled()
                            return
                        }
                        val len = min(chunkSize, pdfBytes.size - offset)
                        out.write(pdfBytes, offset, len)
                        offset += len
                    }
                    out.flush()
                }
                callback.onWriteFinished(arrayOf(PageRange.ALL_PAGES))
            } catch (t: Throwable) {
                callback.onWriteFailed(t.message ?: "Failed writing print PDF stream")
            }
        }
    }

    private inline fun safeNativeCall(block: () -> Unit) {
        try {
            block()
        } catch (_: UnsatisfiedLinkError) {
        }
    }
}
