package dev.basa.android.editor

import android.annotation.SuppressLint
import android.content.Context
import android.content.ContextWrapper
import android.graphics.Bitmap
import android.graphics.Color as AndroidColor
import android.graphics.ImageDecoder
import android.graphics.pdf.PdfRenderer
import android.net.Uri
import android.os.Message
import android.os.ParcelFileDescriptor
import android.view.View
import android.webkit.CookieManager
import android.webkit.GeolocationPermissions
import android.webkit.PermissionRequest
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.MediaController
import android.widget.VideoView
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.pager.VerticalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.DialogWindowProvider
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.ui.BasaSheet
import dev.basa.android.ui.FailureState
import dev.basa.android.ui.GlassButton
import dev.basa.android.ui.GlassIconButton
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.SheetHeader
import dev.basa.android.ui.Space
import java.io.Closeable
import java.io.File
import java.io.IOException
import kotlin.math.roundToInt
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private const val MAX_TEXT_PREVIEW_BYTES = 4L * 1024L * 1024L

private enum class DocumentKind { Html, Image, Text, Audio, Video, Pdf, External }

private sealed interface PreviewState {
    data object Loading : PreviewState
    data class Loaded(val file: File, val kind: DocumentKind, val mime: String) : PreviewState
    data class Failed(val message: String) : PreviewState
}

private fun classifyDocument(name: String, mime: String): DocumentKind {
    val ext = name.substringAfterLast('.', "").lowercase()
    val base = mime.substringBefore(';').trim().lowercase()
    return when {
        ext == "html" || ext == "htm" || base == "text/html" -> DocumentKind.Html
        ext == "pdf" || base == "application/pdf" -> DocumentKind.Pdf
        ext == "svg" || base == "image/svg+xml" -> DocumentKind.Html
        base.startsWith("image/") || ext in setOf("png", "jpg", "jpeg", "gif", "webp", "bmp", "heic", "heif") -> DocumentKind.Image
        base.startsWith("audio/") || ext in setOf("mp3", "m4a", "wav", "ogg", "aac", "flac") -> DocumentKind.Audio
        base.startsWith("video/") || ext in setOf("mp4", "webm", "mkv", "mov", "m4v", "3gp") -> DocumentKind.Video
        base.startsWith("text/") || base == "application/json" || base == "application/xml" || base == "application/javascript" ||
            ext in setOf("txt", "json", "csv", "xml", "yaml", "yml", "log", "ini", "conf", "tsv", "js", "css", "kt", "swift", "py", "ts") ->
            DocumentKind.Text
        else -> DocumentKind.External
    }
}

@Composable
fun DocumentPreview(workspace: Workspace, path: String, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var attempt by remember(path) { mutableIntStateOf(0) }
    var state by remember(path) { mutableStateOf<PreviewState>(PreviewState.Loading) }
    val fallbackTitle = stringResource(R.string.foundation_preview_document)
    val loaded = state as? PreviewState.Loaded
    val filename = loaded?.file?.name ?: path.substringAfterLast('/').ifEmpty { fallbackTitle }
    LaunchedEffect(path, attempt) {
        state = PreviewState.Loading
        state = try {
            val file = workspace.attachment(path, download = true, allowMetered = false)
            val mime = mimeForFileName(file.name)
            PreviewState.Loaded(file, classifyDocument(file.name, mime), mime)
        } catch (error: CancellationException) {
            throw error
        } catch (_: Throwable) {
            PreviewState.Failed(context.getString(R.string.foundation_preview_failed))
        }
    }
    BasaSheet(onClose = onDismiss) { close ->
        Box(Modifier.fillMaxWidth()) {
            SheetHeader(title = filename, closeLabel = stringResource(R.string.foundation_preview_done), onClose = close)
            GlassIconButton(
                icon = R.drawable.foundation_ic_share,
                label = stringResource(R.string.foundation_preview_share),
                // Placed like the header's close button, whose 44 dp glass sits 2 dp inside its touch target.
                modifier = Modifier.align(Alignment.TopEnd).padding(end = Space.screen - 2.dp),
                enabled = loaded != null,
            ) {
                val current = state as? PreviewState.Loaded ?: return@GlassIconButton
                scope.launch {
                    try {
                        FileExchange.shareFile(context, current.file, current.mime)
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Throwable) {
                        workspace.report(error)
                    }
                }
            }
        }
        Box(Modifier.fillMaxWidth().weight(1f).navigationBarsPadding()) {
            when (val current = state) {
                PreviewState.Loading -> LoadingPreview()
                is PreviewState.Failed -> FailureState(current.message) { attempt++ }
                is PreviewState.Loaded -> when (current.kind) {
                    DocumentKind.Html -> HtmlPreview(workspace, path, current.file)
                    DocumentKind.Image -> ImagePreview(current.file)
                    DocumentKind.Text -> TextPreview(current.file)
                    DocumentKind.Audio, DocumentKind.Video -> MediaPreview(current.file, current.kind == DocumentKind.Video)
                    DocumentKind.Pdf -> PdfPreview(workspace, current.file)
                    DocumentKind.External -> ExternalPreview(workspace, current.file, current.mime)
                }
            }
        }
    }
}

@Composable
private fun LoadingPreview() {
    val colors = LocalBasaColors.current
    Column(
        modifier = Modifier.fillMaxSize(),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = androidx.compose.foundation.layout.Arrangement.Center,
    ) {
        CircularProgressIndicator(color = colors.accent)
        Spacer(Modifier.height(Space.inline))
        Text(
            text = stringResource(R.string.foundation_preview_loading),
            style = MaterialTheme.typography.bodyMedium,
            color = colors.secondary,
        )
    }
}

@Composable
private fun ImagePreview(file: File) {
    val context = LocalContext.current
    var attempt by remember(file) { mutableIntStateOf(0) }
    var failure by remember(file, attempt) { mutableStateOf<String?>(null) }
    var bitmap by remember(file, attempt) { mutableStateOf<Bitmap?>(null) }
    LaunchedEffect(file, attempt) {
        failure = null
        bitmap = null
        try {
            bitmap = withContext(Dispatchers.IO) {
                val source = ImageDecoder.createSource(file)
                ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
                    decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
                    val width = info.size.width
                    val height = info.size.height
                    val longest = maxOf(width, height)
                    if (longest > 4096) {
                        val scale = 4096.0 / longest
                        decoder.setTargetSize(
                            (width * scale).roundToInt().coerceAtLeast(1),
                            (height * scale).roundToInt().coerceAtLeast(1),
                        )
                    }
                }
            }
        } catch (error: CancellationException) {
            throw error
        } catch (_: Throwable) {
            failure = context.getString(R.string.foundation_preview_failed)
        }
    }
    val error = failure
    val current = bitmap
    when {
        error != null -> FailureState(error) { attempt++ }
        current != null -> Box(
            Modifier.fillMaxSize().padding(start = Space.screen, end = Space.screen, bottom = Space.end),
            contentAlignment = Alignment.Center,
        ) {
            Image(
                bitmap = current.asImageBitmap(),
                contentDescription = file.name,
                contentScale = ContentScale.Fit,
                modifier = Modifier.fillMaxSize(),
            )
        }
        else -> LoadingPreview()
    }
}

@Composable
private fun TextPreview(file: File) {
    val context = LocalContext.current
    val colors = LocalBasaColors.current
    var attempt by remember(file) { mutableIntStateOf(0) }
    var failure by remember(file, attempt) { mutableStateOf<String?>(null) }
    var text by remember(file, attempt) { mutableStateOf<String?>(null) }
    LaunchedEffect(file, attempt) {
        failure = null
        text = null
        try {
            text = withContext(Dispatchers.IO) {
                if (file.length() > MAX_TEXT_PREVIEW_BYTES) throw IOException()
                file.inputStream().bufferedReader(Charsets.UTF_8).use { it.readText() }
            }
        } catch (error: CancellationException) {
            throw error
        } catch (_: Throwable) {
            failure = context.getString(R.string.foundation_preview_failed)
        }
    }
    val error = failure
    val current = text
    when {
        error != null -> FailureState(error) { attempt++ }
        current != null -> SelectionContainer(
            modifier = Modifier.fillMaxSize().verticalScroll(rememberScrollState())
                .padding(start = Space.screen, end = Space.screen, bottom = Space.end),
        ) {
            Text(
                text = current,
                style = MaterialTheme.typography.bodyMedium.copy(fontFamily = FontFamily.Monospace),
                color = colors.ink,
            )
        }
        else -> LoadingPreview()
    }
}

@Composable
private fun MediaPreview(file: File, video: Boolean) {
    val colors = LocalBasaColors.current
    // The media controller opens a window of its own over the window its context's window manager belongs to. In a
    // sheet that has to be the sheet's window, or the controls open behind the sheet.
    val sheetWindow = (LocalView.current.parent as? DialogWindowProvider)?.window
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        AndroidView(
            factory = { context ->
                VideoView(context).apply {
                    // A media surface is dark in both appearances so letterboxing does not flash white.
                    setBackgroundColor(if (colors.dark) colors.card.toArgb() else colors.ink.toArgb())
                    val controllerContext = if (sheetWindow == null) context else object : ContextWrapper(context) {
                        override fun getSystemService(name: String): Any? =
                            if (name == Context.WINDOW_SERVICE) sheetWindow.windowManager else super.getSystemService(name)
                    }
                    setMediaController(MediaController(controllerContext))
                    setOnPreparedListener { player -> player.isLooping = false }
                    // A file URI keeps `%`, `#` and `?` in the name; a bare path is parsed and decoded as a URI.
                    setVideoURI(Uri.fromFile(file))
                }
            },
            onRelease = { view -> view.stopPlayback() },
            modifier = if (video) {
                Modifier.fillMaxSize()
            } else {
                Modifier.fillMaxWidth().padding(horizontal = Space.screen).height(120.dp)
            },
        )
    }
}

@Composable
private fun PdfPreview(workspace: Workspace, file: File) {
    val context = LocalContext.current
    var attempt by remember(file) { mutableIntStateOf(0) }
    var session by remember(file) { mutableStateOf<PdfSession?>(null) }
    var failure by remember(file, attempt) { mutableStateOf<String?>(null) }
    LaunchedEffect(file, attempt) {
        failure = null
        session = null
        try {
            session = withContext(Dispatchers.IO) { PdfSession.open(file) }
        } catch (error: CancellationException) {
            throw error
        } catch (_: Throwable) {
            failure = context.getString(R.string.foundation_preview_failed)
        }
    }
    val error = failure
    val active = session
    when {
        error != null -> FailureState(error) { attempt++ }
        active == null -> LoadingPreview()
        active.pageCount <= 0 -> FailureState(context.getString(R.string.foundation_preview_failed)) { attempt++ }
        else -> key(active) {
            DisposableEffect(active) {
                onDispose {
                    workspace.scope.launch(Dispatchers.IO) { active.close() }
                }
            }
            val colors = LocalBasaColors.current
            val density = LocalDensity.current
            val pager = rememberPagerState(pageCount = { active.pageCount })
            BoxWithConstraints(Modifier.fillMaxSize()) {
                val widthPx = with(density) { maxWidth.roundToPx() }.coerceAtLeast(1)
                VerticalPager(state = pager, modifier = Modifier.fillMaxSize(), pageSpacing = Space.group) { page ->
                    PdfPage(active, page, widthPx)
                }
                Text(
                    text = "${pager.currentPage + 1} / ${active.pageCount}",
                    style = MaterialTheme.typography.labelMedium,
                    color = colors.secondary,
                    modifier = Modifier.align(Alignment.BottomCenter).padding(Space.group),
                )
            }
        }
    }
}

@Composable
private fun PdfPage(session: PdfSession, index: Int, widthPx: Int) {
    val colors = LocalBasaColors.current
    val pageLabel = stringResource(R.string.foundation_page)
    var bitmap by remember(session, index, widthPx) { mutableStateOf<Bitmap?>(null) }
    var failed by remember(session, index, widthPx) { mutableStateOf(false) }
    LaunchedEffect(session, index, widthPx) {
        bitmap = null
        failed = false
        try {
            bitmap = withContext(Dispatchers.IO) { session.render(index, widthPx) }
        } catch (error: CancellationException) {
            throw error
        } catch (_: Throwable) {
            failed = true
        }
    }
    Box(Modifier.fillMaxSize().background(colors.canvas).padding(horizontal = Space.screen), contentAlignment = Alignment.Center) {
        val current = bitmap
        if (failed) {
            Text(
                text = stringResource(R.string.foundation_preview_failed),
                color = colors.secondary,
                style = MaterialTheme.typography.bodyMedium,
                textAlign = TextAlign.Center,
            )
        } else if (current != null) {
            Image(
                bitmap = current.asImageBitmap(),
                contentDescription = "$pageLabel ${index + 1}",
                contentScale = ContentScale.Fit,
                modifier = Modifier.fillMaxSize(),
            )
        } else {
            CircularProgressIndicator(color = colors.accent)
        }
    }
}

private class PdfSession private constructor(
    private val descriptor: ParcelFileDescriptor,
    private val renderer: PdfRenderer,
) : Closeable {
    val pageCount: Int = renderer.pageCount
    private val lock = Any()
    private var closed = false

    fun render(index: Int, widthPx: Int): Bitmap {
        synchronized(lock) {
            if (closed) throw IOException()
            val page = renderer.openPage(index)
            try {
                val ratio = page.height.toDouble() / page.width.coerceAtLeast(1).toDouble()
                var width = widthPx.coerceIn(1, 4096)
                var height = (width * ratio).roundToInt().coerceAtLeast(1)
                if (height > 8192) {
                    height = 8192
                    width = (height / ratio).roundToInt().coerceAtLeast(1)
                }
                val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
                // A PDF page is white paper regardless of the app's appearance.
                bitmap.eraseColor(AndroidColor.WHITE)
                page.render(bitmap, null, null, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY)
                return bitmap
            } finally {
                page.close()
            }
        }
    }

    override fun close() {
        synchronized(lock) {
            if (closed) return
            closed = true
            try {
                renderer.close()
            } finally {
                descriptor.close()
            }
        }
    }

    companion object {
        fun open(file: File): PdfSession {
            val descriptor = ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)
            try {
                return PdfSession(descriptor, PdfRenderer(descriptor))
            } catch (error: Throwable) {
                descriptor.close()
                throw error
            }
        }
    }
}

@Composable
private fun HtmlPreview(workspace: Workspace, path: String, file: File) {
    var attempt by remember(file, path) { mutableIntStateOf(0) }
    val server = remember(file, path, attempt) {
        ResourceServer(
            root = workspace.root,
            filesToken = randomToken(),
            embedToken = randomToken(),
            mimeLookup = ::androidMimeType,
            embedsOnly = true,
        )
    }
    var registered by remember(server) { mutableStateOf<Boolean?>(null) }
    LaunchedEffect(server) {
        registered = withContext(Dispatchers.IO) {
            server.registerEmbedFolder("preview", path.substringBeforeLast('/', ""))
        }
    }
    when (registered) {
        null -> {
            LoadingPreview()
            return
        }
        false -> {
            FailureState(stringResource(R.string.foundation_preview_failed)) { attempt++ }
            return
        }
        true -> Unit
    }
    val active = server
    val url = active.embedBase + "preview/" + encodePathSegment(file.name)
    var loaded by remember(active, url) { mutableStateOf(false) }
    var failed by remember(active, url) { mutableStateOf(false) }
    if (failed) {
        FailureState(stringResource(R.string.foundation_preview_failed)) { attempt++ }
        return
    }
    Box(Modifier.fillMaxSize()) {
        AndroidView(
            factory = { viewContext ->
                createPreviewWebView(
                    context = viewContext,
                    server = active,
                    url = url,
                    onLoaded = { loaded = true },
                    onFailed = { failed = true },
                )
            },
            onRelease = { view ->
                view.stopLoading()
                view.webViewClient = WebViewClient()
                view.webChromeClient = null
                view.destroy()
            },
            modifier = Modifier.fillMaxSize(),
        )
        if (!loaded) {
            LoadingPreview()
        }
    }
}

@SuppressLint("SetJavaScriptEnabled", "ClickableViewAccessibility")
private fun createPreviewWebView(
    context: Context,
    server: ResourceServer,
    url: String,
    onLoaded: () -> Unit,
    onFailed: () -> Unit,
): WebView {
    val view = WebView(context)
    view.settings.apply {
        javaScriptEnabled = true
        domStorageEnabled = false
        databaseEnabled = false
        allowFileAccess = false
        allowContentAccess = false
        @Suppress("DEPRECATION")
        allowFileAccessFromFileURLs = false
        @Suppress("DEPRECATION")
        allowUniversalAccessFromFileURLs = false
        setSupportMultipleWindows(false)
        javaScriptCanOpenWindowsAutomatically = false
        mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
        loadsImagesAutomatically = true
        builtInZoomControls = false
        displayZoomControls = false
    }
    CookieManager.getInstance().setAcceptThirdPartyCookies(view, false)
    // The drag that scrolls the document must not move the sheet around it.
    view.setOnTouchListener { touched, _ ->
        touched.parent?.requestDisallowInterceptTouchEvent(true)
        false
    }
    view.webViewClient = object : WebViewClient() {
        override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
            val scheme = request.url.scheme?.lowercase()
            if (scheme != "http" && scheme != "https") return null
            return try {
                val converted = request.toResourceRequest()
                if (converted.host != EMBED_HOST || !server.allowsFrame(converted.encodedPath)) {
                    blockedAssetResponse()
                } else {
                    server.serve(converted).toWebResourceResponse()
                }
            } catch (_: Throwable) {
                blockedAssetResponse()
            }
        }

        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
            val uri = request.url
            if (uri.scheme?.lowercase() != "https" || uri.host?.lowercase() != EMBED_HOST) return true
            return !server.allowsFrame(uri.encodedPath ?: "")
        }

        override fun onPageFinished(view: WebView, url: String?) {
            onLoaded()
        }

        override fun onReceivedError(view: WebView, request: WebResourceRequest, error: android.webkit.WebResourceError) {
            if (request.isForMainFrame) onFailed()
        }

        override fun onRenderProcessGone(view: WebView, detail: android.webkit.RenderProcessGoneDetail): Boolean {
            onFailed()
            return true
        }
    }
    view.webChromeClient = object : WebChromeClient() {
        override fun onPermissionRequest(request: PermissionRequest) {
            request.deny()
        }

        override fun onShowFileChooser(
            view: WebView,
            filePathCallback: ValueCallback<Array<Uri>>,
            fileChooserParams: FileChooserParams,
        ): Boolean = false

        override fun onCreateWindow(view: WebView, isDialog: Boolean, isUserGesture: Boolean, resultMsg: Message): Boolean = false

        override fun onGeolocationPermissionsShowPrompt(origin: String?, callback: GeolocationPermissions.Callback) {
            callback.invoke(origin, false, false)
        }
    }
    view.loadUrl(url)
    return view
}

@Composable
private fun ExternalPreview(workspace: Workspace, file: File, mime: String) {
    val context = LocalContext.current
    val colors = LocalBasaColors.current
    val scope = rememberCoroutineScope()
    var failure by remember(file, mime) { mutableStateOf<String?>(null) }
    Column(
        modifier = Modifier.fillMaxSize().padding(Space.screen),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = androidx.compose.foundation.layout.Arrangement.Center,
    ) {
        Icon(
            imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_doc),
            contentDescription = null,
            tint = colors.secondary,
            modifier = Modifier.size(48.dp),
        )
        Text(
            text = stringResource(R.string.foundation_preview_external_hint),
            style = MaterialTheme.typography.bodyMedium,
            color = colors.secondary,
            textAlign = TextAlign.Center,
            modifier = Modifier.padding(top = Space.card),
        )
        failure?.let { message ->
            Text(
                text = message,
                style = MaterialTheme.typography.bodySmall,
                color = colors.danger,
                textAlign = TextAlign.Center,
                modifier = Modifier.padding(top = Space.heading),
            )
        }
        GlassButton(
            text = stringResource(R.string.foundation_preview_open_with),
            modifier = Modifier.padding(top = Space.card),
            prominent = true,
            minHeight = 48.dp,
        ) {
            scope.launch {
                failure = null
                try {
                    FileExchange.openExternalFile(context, file, mime)
                } catch (error: CancellationException) {
                    throw error
                } catch (_: Throwable) {
                    failure = context.getString(R.string.foundation_preview_failed)
                }
            }
        }
    }
}
