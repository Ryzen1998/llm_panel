// The built-in Tailwind is version 4; models write for version 3 (`cdn.tailwindcss.com`), with its
// `tailwind.config = {…}` and its defaults. This runs before the library: it turns the config into
// version 4's own CSS, puts version 3's defaults back where they changed (the upgrade guide's
// list), and gives `bg-black bg-opacity-50` its colour.
(function () {
  "use strict";
  var style = document.createElement("style");
  style.type = "text/tailwindcss";
  var SANS = ["ui-sans-serif", "system-ui", "sans-serif"], SERIF = ["ui-serif", "Georgia", "serif"], MONO = ["ui-monospace", "monospace"];
  var defaults = "@layer base { *, ::after, ::before, ::backdrop, ::file-selector-button { border-color: var(--color-gray-200, currentColor); } " +
    "input::placeholder, textarea::placeholder { color: var(--color-gray-400); } button:not(:disabled), [role=\"button\"]:not(:disabled) { cursor: pointer; } }\n";
  var theme3 = "--radius-sm: 0.125rem; --shadow-sm: 0 1px 2px 0 rgb(0 0 0 / 0.05); --blur-sm: 4px; --default-ring-width: 3px; --default-ring-color: var(--color-blue-500);";
  // a value that can stand in a rule: nothing that would end it
  var value = function (v) {
    if (typeof v === "number") v = String(v);
    if (typeof v !== "string" || /[;{}]/.test(v)) return null;
    return v.replace(/\s*\/\s*<alpha-value>/g, "");
  };
  var key = function (k) { return /^[\w-]+$/.test(k) ? k : null; };
  var kebab = function (s) { return s.replace(/[A-Z]/g, function (c) { return "-" + c.toLowerCase(); }); };
  // {brand: {500: "#…", DEFAULT: "#…"}} → brand-500, brand
  var flat = function (o, each, before) {
    for (var k in o) {
      if (!key(k)) continue;
      var name = k === "DEFAULT" ? before || "" : (before ? before + "-" : "") + k;
      if (o[k] && typeof o[k] === "object" && !Array.isArray(o[k])) flat(o[k], each, name);
      else if (name) each(name, o[k]);
    }
  };
  var VARS = {
    colors: "color", borderRadius: "radius", spacing: "spacing", boxShadow: "shadow", dropShadow: "drop-shadow", screens: "breakpoint",
    animation: "animate", letterSpacing: "tracking", lineHeight: "leading", fontWeight: "font-weight", blur: "blur", transitionTimingFunction: "ease",
  };
  var UTILITIES = {
    width: ["w", "width"], height: ["h", "height"], maxWidth: ["max-w", "max-width"], minWidth: ["min-w", "min-width"], maxHeight: ["max-h", "max-height"],
    minHeight: ["min-h", "min-height"], zIndex: ["z", "z-index"], opacity: ["opacity", "opacity"], backgroundImage: ["bg", "background-image"],
    backgroundSize: ["bg", "background-size"], gridTemplateColumns: ["grid-cols", "grid-template-columns"], gridTemplateRows: ["grid-rows", "grid-template-rows"],
    aspectRatio: ["aspect", "aspect-ratio"], transitionDuration: ["duration", "transition-duration"], borderWidth: ["border", "border-width"], scale: ["scale", "scale"],
  };
  var colours = {};
  var css = function (config) {
    config = config || {};
    var vars = theme3, more = "";
    [config.theme || {}, (config.theme && config.theme.extend) || {}].forEach(function (t) {
      for (var part in VARS) flat(t[part], function (k, v) {
        if (Array.isArray(v)) v = v.join(", ");
        if ((v = value(v)) === null) return;
        if (part === "colors") colours[k] = true;
        vars += " --" + VARS[part] + "-" + k + ": " + v + ";";
      });
      if (t.borderRadius && value(t.borderRadius.DEFAULT || {})) vars += " --radius: " + value(t.borderRadius.DEFAULT) + ";";
      flat(t.fontFamily, function (k, v) {
        v = value(Array.isArray(v) ? v.filter(function (f) { return typeof f === "string"; }).join(", ") : v);
        if (v !== null) vars += " --font-" + k + ": " + v + ";";
      });
      for (var k in t.fontSize || {}) {
        var size = [].concat(t.fontSize[k]), lh = size[1] && (size[1].lineHeight || (typeof size[1] === "string" && size[1]));
        if (!key(k) || value(size[0]) === null) continue;
        vars += " --text-" + k + ": " + value(size[0]) + ";" + (lh && value(lh) !== null ? " --text-" + k + "--line-height: " + value(lh) + ";" : "");
      }
      for (var u in UTILITIES) flat(t[u], function (k, v) {
        if ((v = value(v)) !== null) more += "@utility " + UTILITIES[u][0] + "-" + k + " { " + UTILITIES[u][1] + ": " + v + "; }\n";
      });
      for (var name in t.keyframes || {}) {
        if (!key(name)) continue;
        var frames = "";
        for (var at in t.keyframes[name]) {
          if (!/^[\w%.,\s]+$/.test(at)) continue;
          var props = "";
          for (var p in t.keyframes[name][at]) if (key(p) && value(t.keyframes[name][at][p]) !== null) props += kebab(p) + ": " + value(t.keyframes[name][at][p]) + "; ";
          frames += at + " { " + props + "} ";
        }
        more += "@keyframes " + name + " { " + frames + "}\n";
      }
    });
    var dark = [].concat(config.darkMode || "media");
    if (dark[0] === "class" || dark[0] === "selector") {
      var by = typeof dark[1] === "string" && !/[{};]/.test(dark[1]) ? dark[1] : ".dark";
      more = "@custom-variant dark (&:where(" + by + ", " + by + " *));\n" + more;
    }
    return "@theme { " + vars + " }\n" + more + defaults;
  };
  style.textContent = css();
  document.head.appendChild(style);

  var palette = new Proxy({}, { get: function (_, name) {
    if (typeof name !== "string") return undefined;
    if (/^(black|white)$/.test(name)) return name === "black" ? "#000" : "#fff";
    if (/^(transparent|inherit)$/.test(name)) return name;
    if (name === "current") return "currentColor";
    var all = {};
    [50, 100, 200, 300, 400, 500, 600, 700, 800, 900, 950].forEach(function (n) { all[n] = "var(--color-" + name + "-" + n + ")"; });
    return all;
  } });
  var config = {};
  var tailwind = {
    colors: palette, defaultTheme: { fontFamily: { sans: SANS, serif: SERIF, mono: MONO }, colors: palette }, plugin: function () { return {}; },
    get config() { return config; },
    set config(c) {
      config = c || {};
      style.textContent = css(config);
      opacity(document.querySelectorAll("[class*='-opacity-']"));
    },
  };
  Object.defineProperty(window, "tailwind", { configurable: true, get: function () { return tailwind; }, set: function (t) { if (t && t.config) tailwind.config = t.config; } });

  // `bg-black bg-opacity-50`, `hover:bg-opacity-75`: version 4 has only `bg-black/50`
  var colour = function (c) { return c.indexOf("opacity-") !== 0 && /^(black|white|[a-z]+-\d{2,3}|\[#[0-9a-fA-F]+\])$/.test(c) || colours[c] === true; };
  var opacity = function (list) {
    list.forEach(function (el) {
      var all = Array.prototype.slice.call(el.classList || []);
      all.forEach(function (c) {
        var m = c.match(/^((?:[^\s]+:)?)(bg|text|border|divide|ring|placeholder)-opacity-(\d+|\[[\d.]+\])$/);
        if (!m) return;
        var of = function (before) {
          var start = before + m[2] + "-";
          for (var i = all.length - 1; i >= 0; i--) if (all[i].indexOf(start) === 0 && colour(all[i].slice(start.length))) return all[i].slice(before.length);
          return null;
        };
        // (the plain colour would win: it comes later in the library's CSS)
        var same = of(m[1]), base = same || of("");
        if (!base) return;
        el.classList.add(m[1] + base + "/" + m[3]);
        if (same) el.classList.remove(m[1] + base);
      });
    });
  };
  new MutationObserver(function (changes) {
    var list = [];
    changes.forEach(function (c) {
      if (c.type === "attributes") { list.push(c.target); return; }
      c.addedNodes.forEach(function (n) {
        if (n.nodeType !== 1) return;
        list.push(n);
        n.querySelectorAll("[class*='-opacity-']").forEach(function (e) { list.push(e); });
      });
    });
    opacity(list.filter(function (e) { return typeof e.className === "string" && e.className.indexOf("-opacity-") >= 0; }));
  }).observe(document.documentElement, { attributes: true, attributeFilter: ["class"], childList: true, subtree: true });
})();
