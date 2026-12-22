// LLM Panel's artifact pages: compiles a React artifact (JSX or TSX) with Babel and renders its default
// export into #root. Imports resolve to the built-in libraries; anything else says it isn't
// available offline.
(async function () {
  "use strict";
  var root = document.getElementById("root");
  // ---- what an error means, in words: React's built-in copy says only a number, and a name a library
  // doesn't have says only "undefined"
  var REACT = {
    31: "Objects are not valid as a React child (found: %s). To show a list, use an array; to show an object, one of its values.",
    60: "Can only set one of `children` or `dangerouslySetInnerHTML`.",
    61: "`dangerouslySetInnerHTML` must be in the form `{__html: ...}`.",
    62: "The `style` prop expects a mapping from style properties to values, not a string. For example, style={{marginRight: 8}}.",
    130: "Element type is invalid: expected a string (for built-in components) or a class/function (for composite components) but got: %s. A component used here isn't defined.",
    137: "<%s> is a void element: it can have neither `children` nor `dangerouslySetInnerHTML`.",
    185: "Maximum update depth exceeded. A component sets state again and again, in an effect whose dependencies change on every render or while it renders.",
    200: "Target container is not a DOM element.",
    231: "Expected `%s` listener to be a function, instead got a value of `%s` type.",
    290: "Element ref was given as a string (%s) where that can't work. Use useRef.",
    299: "createRoot(...): Target container is not a DOM element.",
    300: "Rendered fewer hooks than expected. This may be caused by an accidental early return statement.",
    301: "Too many re-renders. A component sets state while it renders, which makes a loop.",
    306: "Element type is invalid. Received a promise that resolves to: %s. Lazy element type must resolve to a class or function.",
    310: "Rendered more hooks than during the previous render. A hook is called after an early return or inside a condition.",
    321: "Invalid hook call. Hooks can only be called inside of the body of a function component.",
    426: "A component suspended while responding to synchronous input. Wrap it in <Suspense>, or the update in startTransition.",
  };
  // names the component takes from a library that the library doesn't have: [{name, from, lib, close, …how it's used}], known
  // before it runs. Told of only when something fails for want of one: many are behind a check.
  var absent = [];
  var lacks = function (a) {
    return "\"" + a.name + "\" isn't in the built-in " + a.lib + "." + (a.close.length ? " Close to it there: " + a.close.join(", ") + "." : "");
  };
  var explain = function (message) {
    message = String(message);
    var n = /Minified React error #(\d+)/.exec(message);
    if (n) {
      var args = [];
      message.replace(/args(?:\[\]|%5B%5D)=([^&;\s]*)/g, function (_, a) { try { a = decodeURIComponent(a); } catch (e) {} args.push(a); return _; });
      if (n[1] === "130" && args[0] === "undefined") {
        var drawn = absent.filter(function (a) { return a.drawn; });
        if (!drawn.length) drawn = absent;
        if (drawn.length) return drawn.map(lacks).join(" ");
      }
      if (!REACT[n[1]]) return message;
      return REACT[n[1]].replace(/%s/g, function () { return args.shift() || "nothing"; });
    }
    // "(0, _drei.useThing) is not a function", "THREE.Geometry is not a constructor"; Firefox: "_lib.Thing is undefined"
    var word = /(?:^|[^\w$.])([\w$]+)\.([\w$]+)\)? is (?:not a (?:function|constructor)|undefined)/.exec(message);
    var read = /undefined \(reading '([^']+)'\)/.exec(message), base = /^(?:Uncaught TypeError: )?Class extends value undefined/.test(message);
    var one = absent.filter(function (a) {
      return word ? a.from === word[1] && a.name === word[2] : read ? a.reads.indexOf(read[1]) >= 0 : base && a.extended;
    })[0];
    return one ? lacks(one) : message;
  };
  window.__lpExplain = explain;
  // the names in a library most like one it doesn't have
  var close = function (all, name) {
    var low = name.toLowerCase();
    var words = name.match(/[A-Z]?[a-z]{4,}/g) || [];
    var near = function (k) {
      var l = k.toLowerCase();
      if (l === low) return 3;
      if (Math.min(l.length, low.length) > 3 && (l.indexOf(low) >= 0 || (low.indexOf(l) >= 0 && l.length > low.length / 2))) return 2;
      return words.length > 1 && words.filter(function (w) { return l.indexOf(w.toLowerCase()) >= 0; }).length > words.length / 2 ? 1 : 0;
    };
    return all.map(function (k) { return [near(k), k]; }).filter(function (p) { return p[0] && p[1] !== "default"; })
      .sort(function (a, b) { return b[0] - a[0] || a[1].length - b[1].length; }).slice(0, 3).map(function (p) { return p[1]; });
  };
  // looks through the compiled code, where types and imports nobody uses are gone already
  var look = function (code) {
    var find = /(?:^|\n)\s*(?:var|const|let) ([\w$]+) = (?:_interopRequire\w+\()?require\("([^"]+)"\)/g, m;
    while ((m = find.exec(code))) {
      var it = modules[m[2]], from = m[1], seen = {};
      if (!it || /\.css$/.test(m[2])) continue;
      var use = new RegExp("(^|[^\\w$.])" + from.replace(/\$/g, "\\$") + "\\.([A-Za-z_$][\\w$]*)(?![\\w$]|\\s*=[^=])", "g"), u;
      while ((u = use.exec(code))) {
        var name = u[2], a = seen[name];
        if (a === null || name === "default" || name === "__esModule") continue;
        if (!a) {
          try { if (it[name] !== undefined) { seen[name] = null; continue; } } catch (e) { continue; }
          a = seen[name] = { name: name, from: from, lib: m[2], reads: [], close: close(names.has(it) ? names.get(it)() : Object.keys(it), name) };
          absent.push(a);
        }
        var before = code.slice(Math.max(0, u.index - 40), u.index + u[1].length), read = /^\.([\w$]+)/.exec(code.slice(use.lastIndex, use.lastIndex + 80));
        if (/createElement\(\s*$/.test(before)) a.drawn = true;
        if (/\bextends\s+$/.test(before)) a.extended = true;
        if (read) a.reads.push(read[1]);
      }
    }
  };

  // ---- the height of the page. A component's outer element is often `height: 100%`: the root fills the
  // window for it, and grows with a longer page (the stylesheet's grid). Where something is drawn to the
  // size it finds (a 3D scene, a chart, a list that scrolls by itself), growing with it would never end or
  // never go back: there the root is the window's height, as in a page with `html, body, #root { height: 100% }`.
  var html = document.documentElement;
  var measure = function () {
    var all = Array.prototype.slice.call(root.getElementsByTagName("*"), 0, 2000);
    var high = function (el) { return el.getBoundingClientRect().height; };
    var x = scrollX, y = scrollY, view = html.clientHeight;
    html.setAttribute("data-lp-fixed", "");
    var before = all.map(high);
    root.style.setProperty("height", "calc(100% + 240px)", "important");
    var after = all.map(high);
    root.style.removeProperty("height");
    var follows = {};
    var grows = function (el) { var i = all.indexOf(el); return i >= 0 && Math.abs(after[i] - before[i]) > 1; };
    // out of the flow (a backdrop), it makes nothing longer
    var apart = function (el) {
      for (; el && el !== root; el = el.parentElement) if (/^(absolute|fixed)$/.test(getComputedStyle(el).position)) return true;
      return false;
    };
    var fixed = all.some(function (el, i) {
      if (/^(canvas|video|iframe|svg)$/i.test(el.tagName)) {
        // (a small picture beside words isn't what the page is for)
        if (!/^canvas$/i.test(el.tagName) && before[i] < view / 3) return false;
        return (grows(el) || grows(el.parentElement)) && !apart(el);
      }
      return after[i] - before[i] > 1 && before[i] > view / 3 && /^(auto|scroll)$/.test(getComputedStyle(el).overflowY) && !apart(el);
    });
    if (!fixed) html.removeAttribute("data-lp-fixed");
    // words under such a scene: the page goes on in the colour of its outer element
    var box = root.firstElementChild, back = "";
    if (fixed && box && root.scrollHeight > root.clientHeight + 1 && grows(box)) back = getComputedStyle(box).backgroundColor;
    html.style.setProperty("--lp-back", back && back !== "rgba(0, 0, 0, 0)" ? back : "transparent");
    if (scrollX !== x || scrollY !== y) scrollTo(x, y);
  };
  var last = 0, later = 0, pause = 250;
  new MutationObserver(function (changes) {
    if (later || !changes.some(function (c) { return c.addedNodes.length || c.removedNodes.length; })) return;
    var wait = last ? Math.max(0, last + pause - performance.now()) : 0;
    // (a page that changes all the time spends little of it on this, however large it is)
    var go = function () { later = 0; var t = performance.now(); measure(); last = performance.now(); pause = Math.max(250, 30 * (last - t)); };
    // the first before anything is on screen
    if (wait) later = setTimeout(go, wait);
    else go();
  }).observe(root, { childList: true, subtree: true });

  var fail = function (message) {
    var box = document.createElement("pre");
    box.id = "lp-error";
    box.textContent = message;
    root.replaceChildren(box);
    if (window.__lpReport) window.__lpReport(message.split("\n")[0]);
  };
  // a module object: named members of a global, with the global as its default
  var names = new Map();
  var mod = function (lib, extra) {
    var it = new Proxy({}, {
      get: function (_, k) {
        if (k === "__esModule") return true;
        if (k === "default") return lib;
        if (extra && k in extra) return extra[k];
        return lib[k];
      },
      has: function (_, k) { return k === "default" || k === "__esModule" || k in lib; },
    });
    names.set(it, function () { return Object.keys(lib).concat(Object.keys(extra || {})).filter(function (k, i, all) { return all.indexOf(k) === i; }); });
    return it;
  };
  // an icon lucide doesn't have (or had under another name) draws as a small neutral glyph instead of failing
  var icon = function (props) {
    props = props || {};
    var size = props.size || 24;
    return React.createElement("svg", {
      width: size, height: size, viewBox: "0 0 24 24", fill: "none", stroke: props.color || "currentColor",
      strokeWidth: props.strokeWidth || 2, strokeLinecap: "round", strokeLinejoin: "round", className: props.className, style: props.style,
    }, React.createElement("circle", { cx: 12, cy: 12, r: 9 }), React.createElement("circle", { cx: 12, cy: 12, r: 1.5, fill: "currentColor" }));
  };
  var lucide = window.LucideReact || {};
  var icons = new Proxy({}, {
    get: function (_, k) { return k === "__esModule" ? true : k === "default" ? icons : k in lucide ? lucide[k] : /^[A-Z]/.test(k) ? icon : undefined; },
  });
  var jsx = function (type, props, key) {
    return React.createElement(type, key === undefined ? props : Object.assign({}, props, { key: key }));
  };
  var selfRendered = false;
  var createRoot = ReactDOM.createRoot, legacyRender = ReactDOM.render;
  ReactDOM.createRoot = function () { selfRendered = true; return createRoot.apply(ReactDOM, arguments); };
  ReactDOM.render = function () { selfRendered = true; return legacyRender.apply(ReactDOM, arguments); };
  var modules = {
    "react": mod(React),
    "react-dom": mod(ReactDOM),
    "react-dom/client": mod(ReactDOM),
    "react/jsx-runtime": mod({ jsx: jsx, jsxs: jsx, jsxDEV: jsx, Fragment: React.Fragment }),
    "lucide-react": icons,
  };
  if (window.Chart) modules["chart.js"] = modules["chart.js/auto"] = mod(window.Chart, { Chart: window.Chart, registerables: [] });
  if (window.d3) modules["d3"] = mod(window.d3);
  if (window.THREE) modules["three"] = mod(window.THREE);
  if (window.mermaid) modules["mermaid"] = mod(window.mermaid);
  if (window.Recharts) modules["recharts"] = mod(window.Recharts);
  if (window.lucide) modules["lucide"] = mod(window.lucide);
  if (window.jQuery) modules["jquery"] = mod(window.jQuery, { $: window.jQuery, jQuery: window.jQuery });
  if (window.bootstrap) modules["bootstrap"] = mod(window.bootstrap);
  // the later libraries (libs.rs): [global, path in the package, member, name] for each the component imports
  var more = window.__lpLibs || {};
  var part = function (lib, l) {
    var last = l[1].replace(/\.m?js$/, "").split("/").pop();
    if (l[2]) return mod(lib[l[2]], (function (o) { o[l[2]] = lib[l[2]]; return o; })({}));
    if (l[3] === "dayjs" && /^plugin\//.test(l[1])) return mod(window["dayjs_plugin_" + last]);
    if (l[3] === "hljs" && last) return mod(function () { return lib.getLanguage(last); });
    if (l[3] === "syntax-highlighter" && /styles/.test(l[1])) return /styles\/(prism|hljs)$/.test(l[1]) ? lib.styles : mod({ lpName: last });
    if (l[3] === "date-fns" && /^locale/.test(l[1])) return last === "locale" ? mod(lib.locale) : mod(lib.locale[last.replace("-", "")]);
    // `import debounce from "lodash/debounce"`; the rest of the library by its names too
    if (last && lib[last] !== undefined && l[3] !== "ui") return mod(lib[last], lib);
    return null;
  };
  for (var spec in more) {
    var l = more[spec], lib = window[l[0]];
    if (lib === undefined) continue;
    var own = {};
    // a library that is one function goes by its name too: `import { saveAs }`, `import { marked }`, `import { Howl }`
    own[l[0]] = lib;
    if (l[3] === "howler") own.Howler = window.Howler;
    if (l[3] === "katex") own.renderMathInElement = window.renderMathInElement;
    if (l[3] === "clsx") own.classNames = lib;
    modules[spec] = part(lib, l) || (lib.__esModule ? mod(lib.default === undefined ? lib : lib.default, Object.assign({}, lib, own)) : mod(lib, own));
  }
  var builtIn = "React, Recharts, lucide-react, @/components/ui, framer-motion, zustand, Chart.js, D3, Three.js with @react-three/fiber and drei, lodash, date-fns, react-markdown and Tailwind classes, among others";
  try {
    var source = await (await fetch("source.jsx")).text();
    // a component never exported: the last one named at the start of a line, or App
    if (!/\bexport\s+default\b|\bexport\s*\{|\bmodule\.exports\b|createRoot|ReactDOM\.render|\bexport\s+(?:const|function|class)\b/.test(source)) {
      var named = [], find = /^(?:async\s+)?(?:function|class|const|let|var)\s+([A-Z]\w*)/gm, m;
      while ((m = find.exec(source))) if (/[a-z]/.test(m[1]) || m[1].length === 1) named.push(m[1]);
      if (named.length) source += "\nexport default " + (named.indexOf("App") >= 0 ? "App" : named[named.length - 1]) + ";";
    }
    var code = Babel.transform(source, {
      filename: "App.tsx",
      presets: [["react", { runtime: "classic" }], "typescript"],
      plugins: ["transform-modules-commonjs"],
    }).code;
    // ES modules the component imports (three's add-ons): loaded before it runs
    var specs = [];
    code.replace(/require\("([^"]+)"\)/g, function (_, s) { specs.push(s); return _; });
    for (var i = 0; i < specs.length; i++) {
      var s = specs[i];
      if (modules[s]) continue;
      // a stylesheet beside the component: Tailwind is here without it
      if (/\.(css|scss|sass|less)$/.test(s)) { modules[s] = {}; continue; }
      // `bootstrap/dist/js/bootstrap.bundle.min.js`
      var file = s.match(/^(bootstrap|jquery|recharts)\/.+\.js$/);
      if (file && modules[file[1]]) { modules[s] = modules[file[1]]; continue; }
      var addon = s.match(/^three\/(?:examples\/jsm|addons)\/(.+?)(?:\.js)?$/);
      if (addon) {
        try { modules[s] = await import("/lib/three/addons/" + addon[1] + ".js"); }
        catch (e) { throw new Error("\"" + s + "\" isn't built in. Three's usual controls, loaders, geometries and passes are."); }
      }
    }
    var require = function (name) {
      if (modules[name]) return modules[name];
      if (/^(\.{0,2}|@|~|src)\//.test(name)) throw new Error("\"" + name + "\" is another file, and an artifact is one file: its parts belong in it.");
      throw new Error("\"" + name + "\" isn't built in. " + (window.__lpNear && __lpNear(name) || "Built in: " + builtIn + "."));
    };
    look(code);
    var module = { exports: {} };
    // hooks used without an import: there under their names, unless the component has its own
    var hooks = Object.keys(React).filter(function (k) { return /^(use[A-Z]|Fragment$|memo$|forwardRef$|createContext$|Suspense$|lazy$)/.test(k); });
    new Function("require", "module", "exports", "React", hooks.join(), "return (function () {" + code + "\n}).call(this);")
      .apply(undefined, [require, module, module.exports, React].concat(hooks.map(function (k) { return React[k]; })));
    if (selfRendered) return;
    var exp = module.exports;
    var App = exp.default || exp.App;
    if (!App) {
      for (var k in exp) if (typeof exp[k] === "function") { App = exp[k]; break; }
    }
    if (!App) throw new Error("The component has no default export to show.");
    var Boundary = (function (Base) {
      function B(p) { Base.call(this, p); this.state = { failed: false }; }
      B.prototype = Object.create(Base.prototype);
      B.getDerivedStateFromError = function (error) { return { failed: true, error: error }; };
      B.prototype.componentDidCatch = function (error, info) {
        // the component it was in, and those around it: of the stack only that is the artifact's own
        var own = " " + (code.match(/\b(?:function|class|const|let|var)\s+[A-Z]\w*/g) || []).map(function (w) { return w.split(/\s+/)[1]; }).join(" ") + " ";
        var inside = [];
        String(info && info.componentStack || "").split("\n").forEach(function (l) {
          var n = /^\s*(?:at |in )?([\w$]+)/.exec(l);
          if (n && own.indexOf(" " + n[1] + " ") >= 0 && inside.indexOf(n[1]) < 0) inside.push(n[1]);
        });
        this.setState({ inside: inside });
        if (window.__lpReport) window.__lpReport(String(error && error.message || error), inside.length ? "component " + inside[0] : "");
      };
      B.prototype.render = function () {
        var e = this.state.error, inside = this.state.inside || [];
        if (this.state.failed) return React.createElement("pre", { id: "lp-error" }, explain(e && e.message || e) + (inside.length ? "\n\nIn " + inside.slice(0, 6).join(", in ") : ""));
        return this.props.children;
      };
      return B;
    })(React.Component);
    createRoot.call(ReactDOM, root).render(React.createElement(Boundary, null, React.createElement(App)));
  } catch (e) {
    fail(explain((e && (e.message || e)) || e));
  }
})();
