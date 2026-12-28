package io.github.georgexie2333.usque

import android.annotation.SuppressLint
import android.app.Activity
import android.app.Dialog
import android.os.Handler
import android.os.Looper
import android.view.ViewGroup
import android.webkit.CookieManager
import android.webkit.JavascriptInterface
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebResourceRequest
import android.webkit.WebStorage
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.FrameLayout
import android.widget.ImageButton
import androidx.core.net.toUri
import io.flutter.plugin.common.MethodChannel
import org.json.JSONObject
import java.lang.ref.WeakReference

/**
 * In-app Android WebView for accounts.firefox.com WebChannel sign-in.
 * Mirrors FoxyVPN's BrowserLoginScreen & ArmanVPN's FxaWebChannel while wiping
 * cookies/storage on open and close.
 */
internal class FirefoxSignInWindow(
    private val activity: Activity,
    private val channelProvider: () -> MethodChannel?,
) {
    private val handler = Handler(Looper.getMainLooper())
    private var dialog: Dialog? = null
    private var webView: WebView? = null
    private var closing = false

    companion object {
        private val SESSION_TOKEN_HEX = Regex("^[0-9a-f]{64}$")
        private const val WEBCHANNEL_HOOK_JS =
            """
            (function() {
              if (window.__usqueFxaHooked) return;
              window.__usqueFxaHooked = true;
              var allowedHost = function() {
                var h = (window.location.hostname || '').toLowerCase();
                return h === 'accounts.firefox.com' || h.endsWith('.firefox.com');
              };
              var send = function(o) {
                try {
                  if (!allowedHost()) return;
                  usqueFxaChannel.onMessage(
                    typeof o === 'string' ? o : JSON.stringify(o),
                    window.location.href
                  );
                } catch (e) {}
              };
              var onChannel = function(e) {
                var d = e.detail;
                if (typeof d === 'string') { try { d = JSON.parse(d); } catch (err) { return; } }
                if (d && d.message) send(d);
              };
              window.addEventListener('WebChannelMessageToChrome', onChannel);
              document.addEventListener('WebChannelMessageToChrome', onChannel);
              window.__usqueFxaReply = function(id, messageId, command, data) {
                var detail = { id: id, message: { messageId: messageId, command: command, data: data } };
                window.dispatchEvent(new CustomEvent('WebChannelMessageToContent', { detail: detail }));
                document.dispatchEvent(new CustomEvent('WebChannelMessageToContent', { detail: detail }));
              };
            })();
            """
    }

    private class Bridge(
        view: WebView,
        private val onSession: (String, String) -> Unit,
    ) {
        private val viewRef = WeakReference(view)

        @Volatile private var lastToken: String? = null

        @JavascriptInterface
        fun onMessage(
            payload: String,
            originUrl: String,
        ) {
            val host = runCatching { originUrl.toUri().host?.lowercase() }.getOrNull()
            if (host != "accounts.firefox.com" && host?.endsWith(".firefox.com") != true) {
                return
            }
            val envelope = runCatching { JSONObject(payload) }.getOrNull() ?: return
            val channelId = envelope.optString("id").ifBlank { "account_updates" }
            val message = envelope.optJSONObject("message") ?: return
            val command = message.optString("command")
            val messageId = message.optString("messageId")
            val data = message.optJSONObject("data") ?: JSONObject()
            when (command) {
                "fxaccounts:fxa_status" -> {
                    reply(channelId, messageId, command, """{"capabilities":{},"signedInUser":null}""")
                }

                "fxaccounts:can_link_account" -> {
                    reply(channelId, messageId, command, """{"ok":true}""")
                }

                "fxaccounts:login", "fxaccounts:oauth_login" -> {
                    val token =
                        data
                            .optString("sessionToken", "")
                            .trim()
                            .ifBlank { data.optString("token", "").trim() }
                            .lowercase()
                    val email = data.optString("email", "").trim()
                    if (SESSION_TOKEN_HEX.matches(token) && token != lastToken) {
                        lastToken = token
                        onSession(email, token)
                    }
                    if (messageId.isNotBlank()) {
                        reply(channelId, messageId, command, """{"ok":true}""")
                    }
                }

                else -> {
                    if (messageId.isNotBlank()) {
                        reply(channelId, messageId, command, """{"ok":true}""")
                    }
                }
            }
        }

        private fun reply(
            channelId: String,
            messageId: String,
            command: String,
            dataJson: String,
        ) {
            val view = viewRef.get() ?: return
            val script =
                "window.__usqueFxaReply && window.__usqueFxaReply(" +
                    "${JSONObject.quote(channelId)}, ${JSONObject.quote(messageId)}, " +
                    "${JSONObject.quote(command)}, $dataJson);"
            view.post { val _ = runCatching { view.evaluateJavascript(script, null) } }
        }
    }

    @SuppressLint("SetJavaScriptEnabled")
    fun open(
        url: String,
        userAgent: String,
        reply: MethodChannel.Result,
    ) {
        if (!url.startsWith("https://accounts.firefox.com/")) {
            reply.error("FIREFOX_BROWSER_UNAVAILABLE", "Invalid Firefox sign-in URL.", null)
            return
        }
        close(notify = false)
        clearBrowserData()
        try {
            val modal = Dialog(activity, android.R.style.Theme_Material_Light_NoActionBar_Fullscreen)
            modal.setContentView(R.layout.proton_verification)
            val title = modal.findViewById<android.widget.TextView>(R.id.proton_verification_title)
            title?.setText(R.string.firefox_signin_title)
            val closeButton = modal.findViewById<ImageButton>(R.id.proton_verification_close)
            closeButton?.setOnClickListener { close(notify = true) }

            val view =
                WebView(activity).apply {
                    settings.javaScriptEnabled = true
                    settings.domStorageEnabled = true
                    if (userAgent.isNotBlank() && userAgent.length <= 512) {
                        settings.userAgentString = userAgent
                    }
                    val cookies = CookieManager.getInstance()
                    cookies.setAcceptCookie(true)
                    cookies.setAcceptThirdPartyCookies(this, true)
                    val bridge =
                        Bridge(this) { email, token ->
                            val payload =
                                JSONObject()
                                    .put("email", email)
                                    .put("session_token", token)
                                    .toString()
                                    .toByteArray(Charsets.UTF_8)
                            handler.post {
                                try {
                                    channelProvider()?.invokeMethod("onFirefoxBrowserSession", payload)
                                } finally {
                                    payload.fill(0)
                                }
                            }
                        }
                    addJavascriptInterface(bridge, "usqueFxaChannel")
                    webViewClient =
                        object : WebViewClient() {
                            override fun shouldOverrideUrlLoading(
                                view: WebView,
                                request: WebResourceRequest,
                            ): Boolean {
                                val scheme =
                                    request.url.scheme
                                        ?.lowercase()
                                        .orEmpty()
                                return scheme != "http" && scheme != "https"
                            }

                            override fun onPageStarted(
                                view: WebView,
                                url: String?,
                                favicon: android.graphics.Bitmap?,
                            ) {
                                super.onPageStarted(view, url, favicon)
                                val _ = runCatching { view.evaluateJavascript(WEBCHANNEL_HOOK_JS, null) }
                            }

                            override fun onPageFinished(
                                view: WebView,
                                url: String?,
                            ) {
                                super.onPageFinished(view, url)
                                val _ = runCatching { view.evaluateJavascript(WEBCHANNEL_HOOK_JS, null) }
                            }

                            override fun onRenderProcessGone(
                                view: WebView,
                                detail: RenderProcessGoneDetail,
                            ): Boolean {
                                close(notify = true)
                                return true
                            }
                        }
                    loadUrl(url)
                }
            val container = modal.findViewById<FrameLayout>(R.id.proton_verification_browser)
            container.addView(
                view,
                FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.MATCH_PARENT,
                ),
            )
            modal.setOnCancelListener { close(notify = true) }
            modal.show()
            dialog = modal
            webView = view
            reply.success(true)
        } catch (_: Exception) {
            close(notify = false)
            reply.error("FIREFOX_BROWSER_UNAVAILABLE", "In-app browser sign-in is unavailable.", null)
        }
    }

    fun close(notify: Boolean = false) {
        if (closing) return
        closing = true
        try {
            val view = webView
            webView = null
            if (view != null) {
                view.stopLoading()
                view.removeJavascriptInterface("usqueFxaChannel")
                view.destroy()
            }
            val modal = dialog
            dialog = null
            if (modal != null && modal.isShowing) {
                val _ = runCatching { modal.dismiss() }
            }
            clearBrowserData()
            if (notify) {
                handler.post {
                    channelProvider()?.invokeMethod("onFirefoxBrowserClosed", null)
                }
            }
        } finally {
            closing = false
        }
    }

    private fun clearBrowserData() {
        val _ =
            runCatching {
                CookieManager.getInstance().removeAllCookies(null)
                CookieManager.getInstance().flush()
                WebStorage.getInstance().deleteAllData()
            }
    }
}
