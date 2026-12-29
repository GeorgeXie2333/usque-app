import Cocoa
import FlutterMacOS
import WebKit

private final class WeakScriptMessageHandler: NSObject, WKScriptMessageHandler {
  weak var target: WKScriptMessageHandler?

  init(_ target: WKScriptMessageHandler) {
    self.target = target
  }

  func userContentController(
    _ userContentController: WKUserContentController,
    didReceive message: WKScriptMessage
  ) {
    target?.userContentController(userContentController, didReceive: message)
  }
}

/// Native ephemeral WKWebView window for Firefox Accounts WebChannel sign-in.
/// Uses macOS system WebKit.framework (zero bundled browser binaries).
final class FirefoxSignInWindow: NSObject, NSWindowDelegate, WKScriptMessageHandler,
  WKNavigationDelegate, WKUIDelegate
{
  private static let messageHandlerName = "usqueFxa"

  // WebChannel bridge matching accounts.firefox.com desktop sync protocol.
  private static let webChannelScript = """
    (function() {
      if (window.__usqueFxaHooked) return;
      window.__usqueFxaHooked = true;
      var allowedHost = function() {
        var h = (window.location.hostname || '').toLowerCase();
        return h === 'accounts.firefox.com' || h.endsWith('.firefox.com');
      };
      var reply = function(id, messageId, command, data) {
        var detail = { id: id, message: { messageId: messageId, command: command, data: data } };
        window.dispatchEvent(new CustomEvent('WebChannelMessageToContent', { detail: detail }));
        document.dispatchEvent(new CustomEvent('WebChannelMessageToContent', { detail: detail }));
      };
      var lastToken = '';
      var onChannel = function(e) {
        if (!allowedHost()) return;
        var d = e.detail;
        if (typeof d === 'string') { try { d = JSON.parse(d); } catch (err) { return; } }
        if (!d || !d.message) return;
        var id = d.id || 'account_updates';
        var msg = d.message;
        var cmd = msg.command;
        var mid = msg.messageId;
        if (cmd === 'fxaccounts:fxa_status') {
          reply(id, mid, cmd, { capabilities: {}, signedInUser: null });
        } else if (cmd === 'fxaccounts:can_link_account') {
          reply(id, mid, cmd, { ok: true });
        } else if (cmd === 'fxaccounts:login' || cmd === 'fxaccounts:oauth_login') {
          var data = msg.data || {};
          var token = (data.sessionToken || data.token || '').trim().toLowerCase();
          var email = typeof data.email === 'string' ? data.email : '';
          if (/^[0-9a-f]{64}$/.test(token) && token !== lastToken) {
            lastToken = token;
            try {
              window.webkit.messageHandlers.usqueFxa.postMessage(
                JSON.stringify({ email: email, session_token: token })
              );
            } catch (err) {}
          }
          if (mid) reply(id, mid, cmd, { ok: true });
        } else if (mid) {
          reply(id, mid, cmd, { ok: true });
        }
      };
      window.addEventListener('WebChannelMessageToChrome', onChannel);
      document.addEventListener('WebChannelMessageToChrome', onChannel);
    })();
    """

  private let channel: FlutterMethodChannel
  private var signInWindow: NSWindow?
  private var webView: WKWebView?
  private var onClosed: (() -> Void)?
  private var closed = false

  static func allowedStartURL(_ raw: String) -> URL? {
    guard let url = URL(string: raw),
      url.scheme?.lowercased() == "https",
      url.host?.lowercased() == "accounts.firefox.com"
    else {
      return nil
    }
    return url
  }

  init(
    channel: FlutterMethodChannel,
    parent: NSWindow?,
    url: URL,
    userAgent: String,
    onClosed: @escaping () -> Void
  ) {
    self.channel = channel
    self.onClosed = onClosed
    super.init()

    let configuration = WKWebViewConfiguration()
    configuration.websiteDataStore = .nonPersistent()
    configuration.defaultWebpagePreferences.allowsContentJavaScript = true
    configuration.preferences.isElementFullscreenEnabled = false
    let contentController = configuration.userContentController
    contentController.addUserScript(
      WKUserScript(
        source: Self.webChannelScript,
        injectionTime: .atDocumentStart,
        forMainFrameOnly: true))
    contentController.add(WeakScriptMessageHandler(self), name: Self.messageHandlerName)

    let frame = NSRect(x: 0, y: 0, width: 520, height: 720)
    let webView = WKWebView(frame: frame, configuration: configuration)
    webView.navigationDelegate = self
    webView.uiDelegate = self
    if !userAgent.isEmpty {
      webView.customUserAgent = userAgent
    }

    let window = NSWindow(
      contentRect: frame,
      styleMask: [.titled, .closable, .resizable, .miniaturizable],
      backing: .buffered,
      defer: false)
    window.title = "Usque · Firefox IP Protection"
    window.isReleasedWhenClosed = false
    window.minSize = NSSize(width: 420, height: 560)
    window.delegate = self
    window.contentView = webView
    if let parent {
      let parentFrame = parent.frame
      var origin = NSPoint(
        x: parentFrame.midX - window.frame.width / 2,
        y: parentFrame.midY - window.frame.height / 2)
      if let visible = (parent.screen ?? NSScreen.main)?.visibleFrame {
        origin.x = min(max(origin.x, visible.minX), max(visible.minX, visible.maxX - window.frame.width))
        origin.y = min(max(origin.y, visible.minY), max(visible.minY, visible.maxY - window.frame.height))
      }
      window.setFrameOrigin(origin)
    } else {
      window.center()
    }

    self.webView = webView
    self.signInWindow = window
    window.makeKeyAndOrderFront(nil)
    NSApp.activate(ignoringOtherApps: true)
    webView.load(URLRequest(url: url))
  }

  deinit {
    close(notifyUserClosed: false)
  }

  func close(notifyUserClosed: Bool) {
    guard !closed else { return }
    closed = true
    if let webView {
      webView.configuration.userContentController.removeScriptMessageHandler(
        forName: Self.messageHandlerName)
      webView.configuration.userContentController.removeAllUserScripts()
      webView.stopLoading()
      webView.navigationDelegate = nil
      webView.uiDelegate = nil
    }
    webView = nil
    if let signInWindow {
      signInWindow.delegate = nil
      signInWindow.contentView = nil
      signInWindow.orderOut(nil)
      signInWindow.close()
    }
    signInWindow = nil
    let cleanup = onClosed
    onClosed = nil
    cleanup?()
    if notifyUserClosed {
      channel.invokeMethod("onFirefoxBrowserClosed", arguments: nil)
    }
  }

  func windowWillClose(_ notification: Notification) {
    close(notifyUserClosed: true)
  }

  func userContentController(
    _ userContentController: WKUserContentController,
    didReceive message: WKScriptMessage
  ) {
    guard !closed, message.name == Self.messageHandlerName else { return }
    guard message.frameInfo.isMainFrame else { return }
    let origin = message.frameInfo.securityOrigin
    guard origin.`protocol`.lowercased() == "https",
      origin.host.lowercased() == "accounts.firefox.com"
    else {
      return
    }
    guard let payload = message.body as? String else { return }
    var bytes = Array(payload.utf8)
    guard !bytes.isEmpty, bytes.count <= 4096 else { return }
    let data = FlutterStandardTypedData(bytes: Data(bytes))
    for i in bytes.indices {
      bytes[i] = 0
    }
    channel.invokeMethod("onFirefoxBrowserSession", arguments: data)
  }

  func webView(
    _ webView: WKWebView,
    decidePolicyFor navigationAction: WKNavigationAction,
    decisionHandler: @escaping (WKNavigationActionPolicy) -> Void
  ) {
    if let scheme = navigationAction.request.url?.scheme?.lowercased(),
      scheme == "https" || scheme == "about"
    {
      decisionHandler(.allow)
    } else {
      decisionHandler(.cancel)
    }
  }

  func webView(
    _ webView: WKWebView,
    createWebViewWith configuration: WKWebViewConfiguration,
    for navigationAction: WKNavigationAction,
    windowFeatures: WKWindowFeatures
  ) -> WKWebView? {
    if navigationAction.targetFrame == nil,
      let url = navigationAction.request.url,
      url.scheme?.lowercased() == "https"
    {
      webView.load(navigationAction.request)
    }
    return nil
  }
}
