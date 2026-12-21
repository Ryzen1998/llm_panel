// LLM Panel's artifact pages: the first script of every one. It tells the window around the
// frame about errors, blocked requests and links, which the frame can't follow itself: an
// external link opens only when the user clicks "Open in browser" in the window's bar.
(function () {
  "use strict";
  var post = function (m) {
    m.lp = 1;
    try { parent.postMessage(m, "*"); } catch (e) {}
  };
  var report = function (message, where) {
    post({ t: "error", message: String(message).slice(0, 2000), where: where || "" });
  };
  window.__lpReport = report;
  addEventListener("error", function (e) {
    // a failed <img>/<script> load has no message; the CSP report below covers blocked ones
    if (!(e instanceof ErrorEvent)) return;
    var where = e.lineno ? "line " + e.lineno + (e.colno ? ":" + e.colno : "") : "";
    report(e.message || String(e.error), where);
  }, true);
  addEventListener("unhandledrejection", function (e) {
    var r = e.reason;
    report("Unhandled promise rejection: " + ((r && (r.stack || r.message)) || r));
  });
  document.addEventListener("securitypolicyviolation", function (e) {
    post({ t: "blocked", uri: e.blockedURI || "", directive: e.effectiveDirective || e.violatedDirective || "" });
  });
  var external = function (href) {
    try {
      var u = new URL(href, location.href);
      if (u.origin === location.origin) return null;
      return /^(https?|mailto):$/.test(u.protocol) ? u.href : null;
    } catch (e) { return null; }
  };
  document.addEventListener("click", function (e) {
    var a = e.target && e.target.closest ? e.target.closest("a[href]") : null;
    if (!a) return;
    var url = external(a.getAttribute("href"));
    if (url) {
      e.preventDefault();
      post({ t: "link", url: url });
    } else if (a.target && a.target !== "_self" && !/^#/.test(a.getAttribute("href"))) {
      // a new window can't open here: stay in the frame
      a.removeAttribute("target");
    }
  }, true);
  window.open = function (href) {
    var url = href ? external(String(href)) : null;
    if (url) post({ t: "link", url: url });
    return null;
  };
  // the SVG page's background, from the window's toggle
  addEventListener("message", function (e) {
    if (e.source === parent && e.data && e.data.lp === "bg") document.documentElement.setAttribute("data-lp-bg", e.data.value);
  });
})();
