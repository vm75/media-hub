package top.aalay.mediahub

import android.annotation.SuppressLint
import android.graphics.Color
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.os.SystemClock
import android.widget.Toast
import android.util.Log
import android.view.Gravity
import android.view.KeyEvent
import android.view.View
import android.view.WindowManager
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.media3.common.util.UnstableApi
import androidx.media3.ui.PlayerView
import androidx.webkit.JavaScriptReplyProxy
import androidx.webkit.WebViewAssetLoader
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import androidx.webkit.WebMessageCompat
import java.io.ByteArrayInputStream
import org.json.JSONException
import org.json.JSONObject

private const val TAG = "MediaHubTv"
private const val DOMAIN = WebViewAssetLoader.DEFAULT_DOMAIN
private const val ORIGIN = "https://$DOMAIN"
private const val PAGE = "$ORIGIN/assets/ui/index.html"

@UnstableApi
class TvActivity : ComponentActivity() {
    private var imageCallback: android.webkit.ValueCallback<Array<android.net.Uri>>? = null
    private val chooseImage = registerForActivityResult(androidx.activity.result.contract.ActivityResultContracts.OpenDocument()) { uri ->
        val callback = imageCallback
        imageCallback = null
        callback?.onReceiveValue(uri?.takeIf { it.scheme == "content" }?.let { arrayOf(it) })
    }

    private val updates = TvUpdates(this)
    private val remote by lazy { RemoteHost(this) }
    private var web: WebView? = null
    private lateinit var player: TvPlayer
    private lateinit var server: TvServer
    private var handlingBack = false
    private var remoteWakePending = false

    @SuppressLint("SetJavaScriptEnabled")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (savedInstanceState == null) {
            remote.launchHint(intent.getStringExtra("remote_request"))
            prepareRemoteScreenWake()
        }
        intent.removeExtra("remote_request")
        val root = FrameLayout(this).apply { setBackgroundColor(Color.rgb(10, 13, 20)) }
        setContentView(root)
        hideBars()

        if (!WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER)) {
            setContentView(TextView(this).apply {
                setText(R.string.webview_update_required)
                textSize = 24f
            })
            return
        }

        val webViewPackage = WebViewCompat.getCurrentWebViewPackage(this)
        Log.i(TAG, "WebView provider: ${webViewPackage?.packageName} ${webViewPackage?.versionName}")

        val video = layoutInflater.inflate(R.layout.video, root, false) as PlayerView
        video.visibility = View.INVISIBLE
        root.addView(video, FrameLayout.LayoutParams(1, 1))
        server = TvServer(this, remote)
        player = TvPlayer(this, video, root, server::mediaPolicy)
        val bundled = WebViewAssetLoader.AssetsPathHandler(this)
        val assetName = Regex("assets/[a-zA-Z0-9_.-]+\\.(js|css|ttf|png)")
        val assets = WebViewAssetLoader.Builder()
            .addPathHandler("/assets/ui/", WebViewAssetLoader.PathHandler { path ->
                if (path == "index.html" || assetName.matches(path)) bundled.handle("ui/$path") else null
            })
            .build()

        val view = RemoteWebView(this, ::resetExitPrompt).apply {
            setBackgroundColor(Color.TRANSPARENT)
            settings.javaScriptEnabled = true
            settings.domStorageEnabled = true
            settings.allowFileAccess = false
            settings.allowContentAccess = false
            settings.setSupportMultipleWindows(false)
            isFocusableInTouchMode = true
            // Size the reference 1440px canvas against the actual TV viewport.
            settings.useWideViewPort = true
            settings.loadWithOverviewMode = true
            webChromeClient = object : android.webkit.WebChromeClient() {
                override fun onShowFileChooser(view: WebView, callback: android.webkit.ValueCallback<Array<android.net.Uri>>, params: FileChooserParams): Boolean {
                    if (view !== web || imageCallback != null) return false
                    imageCallback = callback
                    try {
                        chooseImage.launch(arrayOf("image/jpeg", "image/png", "image/webp"))
                    } catch (_: android.content.ActivityNotFoundException) {
                        imageCallback = null
                        callback.onReceiveValue(null)
                        Toast.makeText(this@TvActivity, "No image picker available", Toast.LENGTH_SHORT).show()
                    }
                    return true
                }
            }
            webViewClient = object : WebViewClient() {
                override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean =
                    !request.isForMainFrame || request.url.buildUpon().fragment(null).build().toString() != PAGE

                override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse =
                    assets.shouldInterceptRequest(request.url)
                        ?: request.url.takeIf { request.method == "GET" && !request.isForMainFrame &&
                            it.scheme == "https" && it.host == DOMAIN && it.path == "/artwork" }?.let(server::artwork)
                        ?: WebResourceResponse(
                        "text/plain", "UTF-8", 403, "Forbidden", emptyMap(),
                        ByteArrayInputStream(ByteArray(0))
                    )

                override fun onPageStarted(view: WebView, url: String, favicon: android.graphics.Bitmap?) {
                    remote.resetUi()
                    player.resetPage()
                    server.disconnect()
                    server.releaseAll()
                }

                override fun onPageFinished(view: WebView, url: String) {
                    if (url == PAGE) Log.i(TAG, "Bundled UI page finished loading")
                }

                override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
                    Log.w(TAG, "WebView renderer exited: crashed=${detail.didCrash()}, priority=${detail.rendererPriorityAtExit()}")
                    if (web === view) {
                        remote.resetUi()
                        player.resetPage()
                        server.disconnect()
                    server.releaseAll()
                        destroyWebView()
                        showRendererError(root)
                    }
                    return true
                }
            }
        }
        web = view
        if (WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER)) {
            WebViewCompat.addWebMessageListener(view, "mediaHubServer", setOf(ORIGIN)) { sender, message, source, mainFrame, reply ->
                if (sender === web && mainFrame && source.host == DOMAIN && source.scheme == "https" &&
                    message.type == WebMessageCompat.TYPE_STRING) {
                    val raw = message.data
                    if (raw != null && raw.length <= 6 * 1024 * 1024) {
                        try {
                            val command = JSONObject(raw)
                            if (raw.length <= 8192 || (command.optString("method") == "PUT" &&
                                    command.optString("path").startsWith("/api/v1/local-library/details/"))) {
                                server.receive(command, reply)
                            }
                        } catch (_: JSONException) { }
                    }
                }
            }
            WebViewCompat.addWebMessageListener(view, "mediaHubTv", setOf(ORIGIN)) { sender, message, source, mainFrame, reply ->
                if (sender === web && mainFrame && source.host == DOMAIN && source.scheme == "https" &&
                    message.type == WebMessageCompat.TYPE_STRING
                ) {
                    receiveWebMessage(sender, message.data, reply)
                }
            }
        }
        root.addView(view, FrameLayout.LayoutParams(-1, -1))
        view.requestFocus()
        view.loadUrl(PAGE)
        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() = goBack()
        })
    }

    private fun receiveWebMessage(view: WebView, raw: String?, reply: JavaScriptReplyProxy) {
        if (raw == null || raw.length > 8192) return
        val command = try {
            JSONObject(raw)
        } catch (_: JSONException) {
            return
        }
        if (command.optString("type") == "checkForUpdates") {
            updates.check()
        } else if (command.optString("type") == "showKeyboard") {
            // Let WebView finish processing the DOM key event and its input connection.
            view.post {
                if (web === view && view.hasFocus()) {
                    WindowCompat.getInsetsController(window, view).show(WindowInsetsCompat.Type.ime())
                }
            }
        } else {
            player.receive(command, reply)
        }
    }

    private fun showRendererError(root: FrameLayout) {
        val retry = Button(this).apply {
            setText(R.string.retry)
            setOnClickListener { recreate() }
        }
        val message = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER
            addView(TextView(this@TvActivity).apply {
                setText(R.string.webview_stopped)
                textSize = 22f
            })
            addView(retry)
        }
        root.addView(message, FrameLayout.LayoutParams(-1, -1))
        retry.requestFocus()
    }

    private fun destroyWebView() {
        imageCallback?.onReceiveValue(null)
        imageCallback = null
        val view = web ?: return
        web = null
        handlingBack = false
        (view.parent as? FrameLayout)?.removeView(view)
        view.destroy()
    }

    private fun exitApp() {
        if (::player.isInitialized) player.close()
        if (::server.isInitialized) server.close()
        destroyWebView()
        finishAndRemoveTask()
    }

    private var exitDeadline = 0L
    private var exitToast: Toast? = null

    private fun resetExitPrompt() {
        exitDeadline = 0L
        exitToast?.cancel()
        exitToast = null
    }

    private fun goBack() {
        val view = web
        if (view == null) {
            exitApp()
            return
        }
        if (handlingBack) return
        handlingBack = true
        view.evaluateJavascript("window.mediaHubBack ? window.mediaHubBack() : null") { handled ->
            if (web === view) {
                handlingBack = false
                val now = SystemClock.elapsedRealtime()
                val confirmed = now < exitDeadline
                resetExitPrompt()
                when {
                    handled == "true" -> return@evaluateJavascript
                    handled != "false" || confirmed -> exitApp()
                    else -> {
                        exitDeadline = now + 2_000L
                        exitToast = Toast.makeText(this, R.string.back_again_to_exit, Toast.LENGTH_SHORT).also { it.show() }
                    }
                }
            }
        }
    }

    private fun hideBars() {
        if (Build.VERSION.SDK_INT >= 30) {
            window.insetsController?.apply {
                hide(WindowInsets.Type.systemBars())
                systemBarsBehavior = WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            }
        } else {
            @Suppress("DEPRECATION")
            window.decorView.systemUiVisibility = View.SYSTEM_UI_FLAG_FULLSCREEN or View.SYSTEM_UI_FLAG_HIDE_NAVIGATION or
                View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY or View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN or
                View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION or View.SYSTEM_UI_FLAG_LAYOUT_STABLE
        }
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) {
            hideBars()
            if (remoteWakePending) {
                setRemoteScreenWake(false)
                remoteWakePending = false
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        remote.launchHint(intent.getStringExtra("remote_request"))
        prepareRemoteScreenWake()
        intent.removeExtra("remote_request")
    }

    private fun prepareRemoteScreenWake() {
        if (!remote.hasLaunchHint()) return
        remoteWakePending = true
        setRemoteScreenWake(true)
    }

    @Suppress("DEPRECATION") // The window flag is the API 26 fallback for setTurnScreenOn.
    private fun setRemoteScreenWake(enabled: Boolean) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O_MR1) {
            setTurnScreenOn(enabled)
        } else if (enabled) {
            window.addFlags(WindowManager.LayoutParams.FLAG_TURN_SCREEN_ON)
        } else {
            window.clearFlags(WindowManager.LayoutParams.FLAG_TURN_SCREEN_ON)
        }
    }

    override fun onResume() {
        super.onResume()
        remote.resume()
        updates.resume()
        web?.onResume()
        if (::player.isInitialized) player.foreground(!remote.hasLaunchHint())
    }

    override fun onPause() {
        remote.pause()
        resetExitPrompt()
        if (::player.isInitialized) player.background()
        web?.onPause()
        super.onPause()
    }

    override fun onDestroy() {
        remote.close()
        if (::player.isInitialized) player.close()
        if (::server.isInitialized) server.close()
        destroyWebView()
        updates.close()
        super.onDestroy()
    }
}

private class RemoteWebView(context: android.content.Context, private val resetExitPrompt: () -> Unit) : WebView(context) {
    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (event.action == KeyEvent.ACTION_DOWN && event.keyCode != KeyEvent.KEYCODE_BACK) resetExitPrompt()
        // Handle media/color keys in the focused view, without overriding
        // the restricted AndroidX ComponentActivity.dispatchKeyEvent method.
        val key = tvRemoteKey(event.keyCode)
        if (key != null && hasFocus()) {
            // One action per physical press; repeated toggles or downloads are unsafe.
            if (event.action == KeyEvent.ACTION_DOWN && event.repeatCount == 0 && !event.isCanceled) {
                evaluateJavascript("window.mediaHubRemoteKey?.(" + JSONObject.quote(key) + ")", null)
            }
            return true
        }
        // The focused WebView is the only owner of directional input and activation.
        val center = event.keyCode == KeyEvent.KEYCODE_DPAD_CENTER
        val enter = event.keyCode == KeyEvent.KEYCODE_ENTER || event.keyCode == KeyEvent.KEYCODE_NUMPAD_ENTER
        if ((center || enter) && event.repeatCount > 0) {
            if (event.action == KeyEvent.ACTION_DOWN && event.repeatCount == 1 && event.isLongPress) {
                evaluateJavascript(
                    "(() => { const el = document.activeElement; if (el && el !== document.body && !document.querySelector('dialog[open]')) { el.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 0, detail: 0 })); } })()",
                    null
                )
            }
            return true
        }
        if (!center) return super.dispatchKeyEvent(event)
        return super.dispatchKeyEvent(KeyEvent(
            event.downTime, event.eventTime, event.action, KeyEvent.KEYCODE_ENTER,
            event.repeatCount, event.metaState, event.deviceId, event.scanCode, event.flags, event.source
        ))
    }
}
