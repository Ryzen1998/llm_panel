// LLM Panel's artifact pages: compiles a React artifact (JSX or TSX) with Babel and renders its default
// export into #root. Imports resolve to the built-in libraries; anything else says it isn't
// available offline.
(async function () {
  "use strict";
  var root = document.getElementById("root");
  var fail = function (message) {
    var box = document.createElement("pre");
    box.id = "lp-error";
    box.textContent = message;
    root.replaceChildren(box);
    if (window.__lpReport) window.__lpReport(message.split("\n")[0]);
  };
  // a module object: named members of a global, with the global as its default
  var mod = function (lib, extra) {
    return new Proxy({}, {
      get: function (_, k) {
        if (k === "__esModule") return true;
        if (k === "default") return lib;
        if (extra && k in extra) return extra[k];
        return lib[k];
      },
      has: function (_, k) { return k === "default" || k === "__esModule" || k in lib; },
    });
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
      function B(p) { Base.call(this, p); this.state = { error: null }; }
      B.prototype = Object.create(Base.prototype);
      B.getDerivedStateFromError = function (error) { return { error: error }; };
      B.prototype.componentDidCatch = function (error) { if (window.__lpReport) window.__lpReport(String(error && error.message || error)); };
      B.prototype.render = function () {
        if (this.state.error) return React.createElement("pre", { id: "lp-error" }, String(this.state.error.stack || this.state.error));
        return this.props.children;
      };
      return B;
    })(React.Component);
    createRoot.call(ReactDOM, root).render(React.createElement(Boundary, null, React.createElement(App)));
  } catch (e) {
    fail(String((e && (e.message || e)) || e));
  }
})();
