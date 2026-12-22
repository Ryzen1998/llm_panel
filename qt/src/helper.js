// LocalLM's artifact pages: the first script of every one. It tells the window around the frame
// about errors, blocked requests and links, which the frame can't follow itself: an external link
// opens only when the user clicks "Open in browser" in the window's bar. What a page may not do by
// itself it asks the window for here: copy words (never read them), save a file it made. The
// window decides, not this script: a page could take all of this away and would gain nothing.
(function () {
  "use strict";
  var post = function (m, move) {
    m.lp = 1;
    try { parent.postMessage(m, "*", move || []); } catch (e) {}
  };
  // a new page is running: what the one before it reported is over
  post({ t: "start" });
  var report = function (message, where) {
    post({ t: "error", message: String(message).slice(0, 2000), where: where || "" });
  };
  window.__lpReport = report;
  addEventListener("error", function (e) {
    // a failed <img>/<script> load has no message; the CSP report below covers blocked ones
    if (!(e instanceof ErrorEvent)) return;
    // the line of the artifact's source; another file's (a library's) by its name
    var file = String(e.filename || "").split(/[?#]/)[0];
    var own = !file || file === location.href.split(/[?#]/)[0];
    var where = !e.lineno ? "" : own ? "line " + e.lineno : /^data:/.test(file) ? "" : file.split("/").pop();
    report(e.message || String(e.error), where);
  }, true);
  addEventListener("unhandledrejection", function (e) {
    var r = e.reason;
    report("Unhandled promise rejection: " + ((r && (r.message || r.stack)) || r));
  });
  document.addEventListener("securitypolicyviolation", function (e) {
    var directive = e.effectiveDirective || e.violatedDirective || "";
    // a form with nothing in the page to take its answers
    if (directive === "form-action") post({ t: "form" });
    else post({ t: "blocked", uri: e.blockedURI || "", directive: directive });
  });

  // ---- links
  var parse = function (href) { try { return new URL(href, location.href); } catch (e) { return null; } };
  var external = function (href) {
    var u = parse(href);
    return u && u.origin !== location.origin && /^(https?|mailto):$/.test(u.protocol) ? u.href : null;
  };
  // a page of a site that isn't there ("about.html", "/"): the artifact is one page
  var missing = function (href) {
    var u = parse(href);
    return u && u.protocol === location.protocol && u.origin === location.origin && u.pathname !== location.pathname;
  };
  var made = function (a) { return a.hasAttribute("download") && /^(blob|data):/.test(a.href); };
  document.addEventListener("click", function (e) {
    var a = e.target && e.target.closest ? e.target.closest("a[href]") : null;
    if (!a || made(a)) return;
    var href = a.getAttribute("href");
    var url = external(href);
    if (url) {
      e.preventDefault();
      post({ t: "link", url: url });
    } else if (a.target && a.target !== "_self" && !/^#/.test(href)) {
      // a new window can't open here: stay in the frame
      a.removeAttribute("target");
    }
  }, true);
  window.addEventListener("click", function (e) {
    var a = !e.defaultPrevented && e.target && e.target.closest ? e.target.closest("a[href]") : null;
    if (!a) return;
    if (made(a)) {
      e.preventDefault();
      save(a);
    } else if (missing(a.getAttribute("href"))) {
      e.preventDefault();
      post({ t: "missing", uri: a.getAttribute("href") });
    }
  });
  window.open = function (href) {
    var url = href ? external(String(href)) : null;
    if (url) post({ t: "link", url: url });
    return null;
  };

  // ---- a file the page made (an "Export" button): the window asks where to
  var save = function (a) {
    var name = a.getAttribute("download") || "";
    fetch(a.href).then(function (r) { return r.arrayBuffer(); }).then(function (data) {
      post({ t: "save", name: name, data: data }, [data]);
    }).catch(function (e) { report("The file couldn't be made: " + (e && e.message || e)); });
  };
  // most pages click a link that is in no document, so its click reaches nobody
  var link = HTMLAnchorElement.prototype, click = link.click, dispatch = link.dispatchEvent;
  link.click = function () {
    if (!this.isConnected && made(this)) save(this);
    else click.call(this);
  };
  link.dispatchEvent = function (e) {
    if (e && e.type === "click" && !this.isConnected && made(this)) { save(this); return true; }
    return dispatch.call(this, e);
  };

  // ---- copying
  var waiting = {}, asked = 0;
  var copy = function (text) {
    return new Promise(function (done, refused) {
      var id = ++asked;
      waiting[id] = function (ok) {
        if (ok) done();
        else refused(new DOMException("Copying needs a click in the page first.", "NotAllowedError"));
      };
      post({ t: "copy", id: id, text: String(text) });
    });
  };
  var never = function () { return Promise.reject(new DOMException("A page can't read the clipboard here.", "NotAllowedError")); };
  var board = {
    writeText: copy,
    write: function (items) {
      var item = items && items[0];
      if (!item || item.types.indexOf("text/plain") < 0) return Promise.reject(new DOMException("Only text can be copied here.", "NotAllowedError"));
      return item.getType("text/plain").then(function (b) { return b.text(); }).then(copy);
    },
    readText: never, read: never,
    addEventListener: function () {}, removeEventListener: function () {},
  };
  try { Object.defineProperty(Navigator.prototype, "clipboard", { configurable: true, get: function () { return board; } }); } catch (e) {}
  var exec = document.execCommand;
  document.execCommand = function (name) {
    if (!/^(copy|cut)$/i.test(name)) return exec.apply(document, arguments);
    var el = document.activeElement, text = String(getSelection());
    if (el && /^(TEXTAREA|INPUT)$/.test(el.tagName) && el.selectionStart !== null) text = el.value.slice(el.selectionStart, el.selectionEnd);
    // a page may put words of its own in on "copy"
    var given = new DataTransfer(), ev = new ClipboardEvent("copy", { clipboardData: given, bubbles: true, cancelable: true });
    if (!(el || document).dispatchEvent(ev)) text = given.getData("text/plain");
    if (!text) return false;
    copy(text).catch(function () {});
    if (/^cut$/i.test(name)) exec.call(document, "delete");
    return true;
  };

  addEventListener("message", function (e) {
    if (e.source !== parent || !e.data) return;
    if (e.data.lp === "copied") {
      var f = waiting[e.data.id];
      delete waiting[e.data.id];
      if (f) f(e.data.ok === true);
    }
    // the SVG page's background, from the window's toggle
    if (e.data.lp === "bg") document.documentElement.setAttribute("data-lp-bg", e.data.value);
  });
})();
