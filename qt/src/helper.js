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
    // (a component's page knows what React's error numbers and its libraries' missing names mean)
    if (window.__lpExplain) message = window.__lpExplain(message);
    post({ t: "error", message: String(message).slice(0, 2000), where: where || "" });
  };
  window.__lpReport = report;

  // a library's script for its module (`/lib/esm/…`): most of them set their name only as an ordinary script
  var scripts = {};
  window.__lpScript = function (path) {
    return scripts[path] || (scripts[path] = new Promise(function (done, failed) {
      var s = document.createElement("script");
      s.src = path;
      s.onload = done;
      s.onerror = function () { failed(new Error(path + " didn't load")); };
      document.head.appendChild(s);
    }));
  };

  // ---- a library that isn't here: which of those that are does the same
  var NEAR = [
    [/gsap|velocity|popmotion|react-spring|auto-animate|aos\b|lottie/, "anime.js or Motion (framer-motion)"],
    [/axios|superagent|^ky$|node-fetch|react-query|\bswr\b/, "the browser's own fetch (with no internet here), or data in the page"],
    [/styled-components|emotion|stitches|bulma|materialize|foundation|semantic-ui|uikit|daisyui|picocss|pico\b/, "Tailwind classes or Bootstrap 5"],
    [/@mui|material-ui|@radix|@headlessui|antd|@chakra|@mantine|primereact|react-bootstrap|flowbite|vaul|cmdk|sonner/, "the components of @/components/ui (shadcn's names)"],
    [/react-icons|heroicons|tabler|phosphor|feather|bootstrap-icons|material-icons|iconify|ionicons/, "lucide-react, or Font Awesome's classes"],
    [/apexcharts|highcharts|nivo|visx|victory|amcharts|canvasjs|frappe|billboard|\bc3\b|vega|morris|react-plotly/, "Recharts, Chart.js, ECharts or Plotly"],
    [/underscore|ramda/, "lodash"], [/luxon|date-and-time|spacetime/, "dayjs or date-fns"],
    [/babylon|playcanvas|aframe|ogl\b|regl/, "Three.js"], [/ammo|rapier|oimo|box2d|planck|use-cannon/, "cannon-es (3D) or Matter.js (2D)"],
    [/fabric|konva|paper\b|two\.js|kaboom|kaplay|excalibur|melonjs/, "Pixi.js, Phaser or p5.js"],
    [/redux|mobx|jotai|recoil|valtio|xstate|immer/, "zustand or React's own state"], [/react-hook-form|formik|\byup\b|\bzod\b/, "plain form code with React's state"],
    [/showdown|remarkable|commonmark|snarkdown|mdx/, "marked, markdown-it or react-markdown"], [/prism|shiki|codemirror|monaco|ace-builds/, "highlight.js"],
    [/mathjax|temml/, "KaTeX"], [/exceljs|handsontable|ag-grid|tabulator|datatables|react-table/, "SheetJS (xlsx) for files and a plain table on the page"],
    [/pdf-lib|pdfmake|html2pdf|react-pdf|pdf\.?js/, "jsPDF with html2canvas"], [/quill|tinymce|ckeditor|tiptap|slate|lexical|draft-js/, "EasyMDE"],
    [/dnd|draggable|dragula|interact/, "SortableJS"], [/mapbox|maplibre|openlayers|google.*maps|cesium/, "Leaflet (without map pictures)"],
    [/svelte|solid-js|preact|angular|lit\b|stimulus|htmx/, "React, Vue 3 or Alpine.js"], [/tone|pizzicato|wavesurfer|soundjs/, "Howler or Tone.js"],
    [/swiper|slick|splide|glide|embla|keen-slider/, "a few lines of CSS with scroll-snap"], [/nanoid/, "uuid or crypto.randomUUID()"],
    [/three/, "Three.js with its usual add-ons"], [/crypto-js|bcrypt|jsencrypt/, "the browser's own crypto.subtle"],
  ];
  var near = window.__lpNear = function (name) {
    name = String(name).toLowerCase();
    for (var i = 0; i < NEAR.length; i++) if (NEAR[i][0].test(name)) return "Built in instead: " + NEAR[i][1] + ".";
    return "";
  };
  var told = false;
  window.__lpMissing = function (names) {
    told = true;
    names.forEach(function (n) { report("\"" + n + "\" isn't built in. " + near(n)); });
  };
  addEventListener("error", function (e) {
    // a failed <img>/<script> load has no message; the CSP report below covers blocked ones
    if (!(e instanceof ErrorEvent)) return;
    // the browser put a measurement off to the next picture: nothing went wrong
    if (/^ResizeObserver loop/.test(e.message)) return;
    // the browser's words for an import that has been told of already
    if (told && /^Uncaught TypeError: Failed to resolve module specifier/.test(e.message)) return;
    // the line of the artifact's source; another file's (a library's) by its name
    var file = String(e.filename || "").split(/[?#]/)[0];
    var own = !file || file === location.href.split(/[?#]/)[0];
    var where = !e.lineno ? "" : own ? "line " + e.lineno : /^data:/.test(file) ? "" : file.split("/").pop();
    // a library's name that isn't there: said with what is
    var name = /\b(\w+) is not defined/.exec(e.message || "");
    var other = name && near(name[1]);
    report((e.message || String(e.error)) + (other ? ". " + other : ""), where);
  }, true);
  addEventListener("unhandledrejection", function (e) {
    var r = e.reason;
    report("Unhandled promise rejection: " + ((r && (r.message || r.stack)) || r));
  });
  // a picture, a font or a sound that isn't there leaves the page working: which it was, for a quieter word
  var soft = function (directive, uri) {
    if (/^img/.test(directive)) return "picture";
    if (/^media/.test(directive)) return "sound";
    // a stylesheet of a font service holds nothing but fonts
    if (/^font/.test(directive) || (/^style/.test(directive) && /^https?:\/\/(fonts\.(googleapis|bunny|gstatic)\.|use\.typekit\.net|api\.fontshare\.com|rsms\.me\/inter)/.test(uri))) return "font";
    return "";
  };
  document.addEventListener("securitypolicyviolation", function (e) {
    var directive = e.effectiveDirective || e.violatedDirective || "";
    // a form with nothing in the page to take its answers
    if (directive === "form-action") post({ t: "form" });
    else post({ t: "blocked", uri: e.blockedURI || "", directive: directive, soft: soft(directive, e.blockedURI || ""), near: /^(script|style)/.test(directive) ? near(e.blockedURI) : "" });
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
