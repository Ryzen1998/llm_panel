// The picture on a page LocalLM makes for a drawing (`pages.rs`: an SVG image, a Mermaid diagram):
// how large it stands, and what it's saved as. Ctrl and the wheel, + and -, 0 (100 %) and F (fit)
// change its size, the window's buttons too (`lpView` in artifact-frame.html); a drag moves it. The
// page itself scrolls, so the wheel, the arrows and the bars work as on any page, from the first
// notch. The window is told the size, and asks for a file here (`lpExport`).
(function () {
  "use strict";
  var PAD = 24, STEPS = [10, 25, 33, 50, 67, 75, 90, 100, 125, 150, 200, 300, 400, 600, 800, 1200, 1600, 2400, 3200, 4800, 6400];
  // the element; its own size (px); how it stands: "fit" (all of it), "width" (no wider than the
  // page, and no larger than it is), or "free" at `z`; what makes its file (`show`)
  var item = null, w = 1, h = 1, mode = "fit", z = 1, file = null, told = "";
  var root = document.documentElement;
  var post = function (m, move) { m.lp = 1; try { parent.postMessage(m, "*", move || []); } catch (e) {} };

  var fit = function () { return Math.min((innerWidth - 2 * PAD) / w, (innerHeight - 2 * PAD) / h); };
  var width = function () {
    var to = Math.min(1, (innerWidth - 2 * PAD) / w);
    // (the bar at the side takes 10 px)
    return h * to + 2 * PAD > innerHeight ? Math.min(1, (innerWidth - 10 - 2 * PAD) / w) : to;
  };
  var clamp = function (to) {
    var f = Math.max(fit(), 0.001);
    return Math.max(Math.min(0.1, f), Math.min(Math.max(8, 4 * f), 30000 / Math.max(w, h), to));
  };

  // Its size becomes `to`, and what is at (x, y) of the page stays there.
  var size = function (to, x, y) {
    if (!item) return;
    var r = item.getBoundingClientRect();
    if (x === undefined) { x = root.clientWidth / 2; y = root.clientHeight / 2; }
    var fx = r.width ? (x - r.left) / r.width : 0.5, fy = r.height ? (y - r.top) / r.height : 0.5;
    z = to;
    item.style.width = w * z + "px";
    item.style.height = h * z + "px";
    r = item.getBoundingClientRect();
    scrollTo(scrollX + r.left + fx * r.width - x, scrollY + r.top + fy * r.height - y);
    root.classList.toggle("lp-more", root.scrollWidth > root.clientWidth || root.scrollHeight > root.clientHeight);
    tell();
  };
  var tell = function () {
    var m = item ? { t: "zoom", z: Math.round(z * 100), mode: mode } : { t: "zoom", z: 0, mode: "" };
    if (told !== m.z + m.mode) { told = m.z + m.mode; post(m); }
  };
  var stand = function () { size(Math.max(0.001, mode === "fit" ? fit() : mode === "width" ? width() : clamp(z))); };
  var free = function (to, x, y) { mode = "free"; size(clamp(to), x, y); };
  var step = function (by) {
    var now = Math.round(z * 100), to = by > 0 ? STEPS.find(function (s) { return s > now; }) : STEPS.slice().reverse().find(function (s) { return s < now; });
    free(to ? to / 100 : z * (by > 0 ? 1.5 : 1 / 1.5));
  };
  var act = function (what) {
    if (what === "in") step(1);
    else if (what === "out") step(-1);
    else if (what === "full") free(1);
    else if (what === "fit") { mode = "fit"; stand(); }
  };

  window.lpZoom = {
    // `el` is the picture, `width` × `height` its own size. One drawn again keeps how it stood.
    show: function (el, width, height, how) {
      var first = !item;
      item = el;
      w = width > 0 ? width : 300;
      h = height > 0 ? height : 150;
      file = how.file;
      if (first) mode = how.start;
      el.style.maxWidth = "none";
      stand();
      if (first) scrollTo(0, 0);
    },
    none: function () { item = null; root.classList.remove("lp-more"); tell(); },
    // An SVG's own size: its width and height, or its viewBox's; what a browser takes without either.
    sizeOf: function (svg) {
      var v = (svg.getAttribute("viewBox") || "").trim().split(/[\s,]+/).map(Number);
      var box = v.length === 4 && v[2] > 0 && v[3] > 0 ? [v[2], v[3]] : null;
      var UNITS = { "": 1, px: 1, pt: 4 / 3, pc: 16, mm: 96 / 25.4, cm: 96 / 2.54, "in": 96, em: 16, rem: 16, ex: 8 };
      var side = function (name) {
        var m = /^\s*([\d.]+(?:e[-+]?\d+)?)\s*([a-z]*)\s*$/i.exec(svg.getAttribute(name) || "");
        var px = m && UNITS[m[2].toLowerCase()] ? parseFloat(m[1]) * UNITS[m[2].toLowerCase()] : 0;
        return px > 0 ? px : 0;
      };
      var a = side("width"), b = side("height");
      if (box) return a && b ? [a, b] : a ? [a, a * box[1] / box[0]] : b ? [b * box[0] / box[1], b] : box;
      return [a || 300, b || 150];
    },
    clean: function (svg) { return clean(svg); },
  };

  addEventListener("resize", function () { if (item) stand(); });
  addEventListener("wheel", function (e) {
    if (!e.ctrlKey) return;
    e.preventDefault();
    var by = e.deltaMode === 1 ? e.deltaY * 33 : e.deltaMode === 2 ? e.deltaY * 100 : e.deltaY;
    free(z * Math.exp(-Math.max(-120, Math.min(120, by)) * 0.0018), e.clientX, e.clientY);
  }, { passive: false });
  addEventListener("keydown", function (e) {
    if (e.ctrlKey || e.altKey || e.metaKey) return;
    var what = { "+": "in", "=": "in", "-": "out", "0": "full", f: "fit", F: "fit" }[e.key];
    if (what && item) { e.preventDefault(); act(what); }
  });

  // ---- a drag moves it (a link in a diagram is still clicked when the pointer stays where it is)
  var from = null, moved = false;
  addEventListener("pointerdown", function (e) {
    moved = false;
    if (e.button || e.pointerType === "touch" || !root.classList.contains("lp-more") || e.clientX >= root.clientWidth || e.clientY >= root.clientHeight) return;
    from = { x: e.clientX, y: e.clientY, sx: scrollX, sy: scrollY, id: e.pointerId };
  });
  addEventListener("pointermove", function (e) {
    if (!from || e.pointerId !== from.id) return;
    if (!moved && Math.hypot(e.clientX - from.x, e.clientY - from.y) < 4) return;
    if (!moved) {
      moved = true;
      root.classList.add("lp-drag");
      try { root.setPointerCapture(e.pointerId); } catch (x) {}
    }
    scrollTo(from.sx + from.x - e.clientX, from.sy + from.y - e.clientY);
  });
  var let_go = function () { from = null; root.classList.remove("lp-drag"); };
  addEventListener("pointerup", let_go);
  addEventListener("pointercancel", let_go);
  addEventListener("dragstart", function (e) { e.preventDefault(); });
  addEventListener("click", function (e) {
    if (moved) { e.preventDefault(); e.stopImmediatePropagation(); moved = false; }
  }, true);

  // ---- files
  // An SVG that is saved runs in whatever opens it, without this page's rules: so nothing in it may
  // run, load or lead anywhere. What it shows stays.
  var SVG = "http://www.w3.org/2000/svg", XHTML = "http://www.w3.org/1999/xhtml";
  var WORDS = /^(div|span|p|br|b|i|u|s|em|strong|small|sub|sup|code|pre|ul|ol|li|h[1-6]|table|thead|tbody|tr|td|th|hr|font|center)$/;
  var DATA = /^\s*data:image\/(png|jpe?g|gif|webp|avif|bmp)[;,]/i;
  var css = function (text) {
    // (an escape can spell any of the names below)
    var t = text.replace(/\/\*[\s\S]*?(\*\/|$)/g, " ").replace(/\\(?:([0-9a-f]{1,6})\s?|([\s\S]))/gi, function (all, hex, one) {
      var n = parseInt(hex, 16);
      return hex ? (n > 31 && n < 0x110000 && n !== 92 ? String.fromCodePoint(n) : "") : one === "\\" ? "" : one;
    });
    t = t.replace(/@import[^;]*(;|$)/gi, "").replace(/(-webkit-)?(image-set|cross-fade|paint|src|image|element)\s*\(/gi, "none(");
    return t.replace(/url\s*\(\s*("[^"]*"|'[^']*'|[^)"']*)\s*\)?/gi, function (all, to) {
      var u = to.trim().replace(/^["']|["']$/g, "").trim();
      return /^#/.test(u) || DATA.test(u) || /^data:(font|application\/(x-)?font)/i.test(u) ? all : "none";
    });
  };
  var clean = function (svg) {
    var doc = document.implementation.createDocument(SVG, "svg", null);
    var out = doc.importNode(svg, true);
    doc.replaceChild(out, doc.documentElement);
    [out].concat(Array.from(out.querySelectorAll("*"))).forEach(function (el) {
      if (el !== out && !out.contains(el)) return;
      var name = el.localName.toLowerCase(), target = (el.getAttribute("attributeName") || "").trim().toLowerCase();
      var keep = el.namespaceURI === SVG ? !/^(script|handler|listener|iframe|embed|object|audio|video)$/.test(name) : el.namespaceURI === XHTML && WORDS.test(name);
      if (!keep || /^on|href$/.test(target)) { if (el !== out) el.remove(); return; }
      if (name === "style") el.textContent = css(el.textContent);
      Array.from(el.attributes).forEach(function (a) {
        var n = a.localName.toLowerCase(), v = a.value;
        if (/^on/.test(n) || n === "base" || n === "src" || n === "srcset" || n === "action" || n === "ping" || n === "target"
          || (n === "href" && !/^\s*#/.test(v) && !(name === "image" || name === "feimage" ? DATA.test(v) : false))) el.removeAttributeNode(a);
        else if (n === "style" || /[(\\]/.test(v)) { var c = css(v); if (c !== v) a.value = c; }
      });
    });
    // (comments may hold anything, and instructions name style sheets)
    var walk = doc.createTreeWalker(out, NodeFilter.SHOW_COMMENT | NodeFilter.SHOW_PROCESSING_INSTRUCTION), gone = [];
    while (walk.nextNode()) gone.push(walk.currentNode);
    gone.forEach(function (n) { n.remove(); });
    return new XMLSerializer().serializeToString(out);
  };

  // As large as it's sharp on any screen: twice its size, 2,048 px along its longer side at least
  // and 8,192 at most.
  var pixels = function () {
    var long = Math.max(w, h), k = Math.min(Math.max(2, 2048 / long), 8192 / long);
    return [Math.max(1, Math.round(w * k)), Math.max(1, Math.round(h * k))];
  };
  var save = function (what) {
    var name = (document.title || "picture") + (what === "svg" ? ".svg" : ".png");
    var made = what === "svg" ? file.svg().then(function (text) {
      return new TextEncoder().encode("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n" + text + "\n").buffer;
    }) : file.image().then(function (img) {
      var c = document.createElement("canvas"), to = pixels();
      c.width = to[0];
      c.height = to[1];
      var g = c.getContext("2d");
      if (what === "png") {
        g.fillStyle = getComputedStyle(document.body).backgroundColor;
        g.fillRect(0, 0, c.width, c.height);
      }
      g.drawImage(img, 0, 0, c.width, c.height);
      return new Promise(function (ok, no) { c.toBlob(function (b) { if (b) ok(b.arrayBuffer()); else no(new Error("it is too large")); }, "image/png"); });
    });
    made.then(function (data) { post({ t: "save", name: name, data: data }, [data]); }).catch(function (e) {
      if (window.__lpReport) window.__lpReport("The picture couldn't be made: " + ((e && e.message) || e));
    });
  };

  addEventListener("message", function (e) {
    var d = e.data;
    if (e.source !== parent || !d || !item) return;
    if (d.lp === "view") act(d.what);
    else if (d.lp === "export") save(d.what);
  });
})();
