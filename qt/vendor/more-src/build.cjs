// Makes qt/vendor/more/ from the packages package-lock.json pins (each with its checksum). Run by hand:
//
//     node qt/vendor/more-src/build.cjs <folder with node_modules>
//
// Where a package has a plain-script build that sets a global, that file is taken as it is. The others (modules
// only, or parts of a package) are joined here into one script that sets a global: every file goes through the
// Babel in this repo (modules to CommonJS, comments and spaces out), no package's own script runs, and React,
// ReactDOM and THREE are always the page's. For `import`, esm/NAME.js re-exports the global's members.
const fs = require('fs'), path = require('path'), vm = require('vm');
const here = __dirname, vendor = path.join(here, '..'), out = path.join(vendor, 'more');
const nm = path.resolve(process.argv[2] || '', 'node_modules');
if (!fs.existsSync(nm)) throw new Error('usage: build.cjs <folder with node_modules>');
const Babel = require('../babel.js');
const read = f => fs.readFileSync(f, 'utf8');
const copied = new Set();
const pkg = f => (copied.add(f.split('/').slice(0, f[0] === '@' ? 2 : 1).join('/')), read(path.join(nm, f)));
const write = (name, text) => { const f = path.join(out, name); fs.mkdirSync(path.dirname(f), { recursive: true }); fs.writeFileSync(f, text); };

// ---------------------------------------------------------------- the joiner
// what a bundle takes from the page
const EXTERNAL = {
  react: 'globalThis.React', 'react-dom': 'globalThis.ReactDOM', three: 'globalThis.THREE', katex: 'globalThis.katex',
  'react/jsx-runtime': 'lpJsx', 'react/jsx-dev-runtime': 'lpJsx', 'chart.js': 'lpChart',
  '@react-three/fiber': 'globalThis.lpFiber', 'react-dom/client': 'globalThis.ReactDOM',
};
const CONDITIONS = ['browser', 'import', 'module', 'default'];
const pick = e => {
  if (typeof e === 'string') return e;
  if (Array.isArray(e)) return pick(e[0]);
  if (e && typeof e === 'object') for (const c of Object.keys(e)) if (CONDITIONS.includes(c)) { const r = pick(e[c]); if (r) return r; }
};
const isFile = f => { try { return fs.statSync(f).isFile(); } catch { return false; } };
const asFile = f => [f, f + '.js', f + '.mjs', f + '.cjs', f + '.json', path.join(f, 'index.js'), path.join(f, 'index.mjs')].find(isFile);
const homeOf = f => { let d = path.dirname(f); while (!isFile(path.join(d, 'package.json')) || !JSON.parse(read(path.join(d, 'package.json'))).name) d = path.dirname(d); return d; };
function inPackage(dir, sub) {
  const p = JSON.parse(read(path.join(dir, 'package.json')));
  let to;
  if (p.exports) {
    const ex = typeof p.exports === 'string' || !Object.keys(p.exports)[0].startsWith('.') ? { '.': p.exports } : p.exports;
    to = pick(ex[sub]);
    if (!to) for (const k of Object.keys(ex)) if (k.includes('*')) {
      const [a, b] = k.split('*');
      if (sub.startsWith(a) && sub.endsWith(b)) to = (pick(ex[k]) || '').replace('*', sub.slice(a.length, sub.length - b.length));
    }
  }
  if (!to) to = sub === '.' ? (typeof p.browser === 'string' ? p.browser : p.module || p.main || 'index.js') : sub;
  const f = asFile(path.join(dir, to));
  if (f && p.browser && typeof p.browser === 'object') {
    const swap = p.browser['./' + path.relative(dir, f)];
    if (swap) return asFile(path.join(dir, swap));
    if (swap === false) return 'empty';
  }
  return f;
}
function resolve(spec, from) {
  if (spec.startsWith('.') || spec.startsWith('/')) {
    const f = asFile(path.resolve(path.dirname(from), spec));
    if (!f) throw new Error(`${spec} from ${from}: not found`);
    if (!f.includes('node_modules')) return f;
    const home = homeOf(f), swap = JSON.parse(read(path.join(home, 'package.json'))).browser;
    const to = swap && typeof swap === 'object' ? swap['./' + path.relative(home, f)] : undefined;
    return to === false ? 'empty' : to ? asFile(path.join(home, to)) : f;
  }
  const parts = spec.split('/'), name = parts.splice(0, spec[0] === '@' ? 2 : 1).join('/');
  let d = from.includes('node_modules') ? path.dirname(from) : nm;
  if (spec[0] === '#') { const h = homeOf(from), i = JSON.parse(read(path.join(h, 'package.json'))).imports; return asFile(path.join(h, pick(i[spec]))); }
  for (;;) {
    const dir = path.basename(d) === 'node_modules' ? path.join(d, name) : path.join(d, 'node_modules', name);
    if (isFile(path.join(dir, 'package.json'))) { const f = inPackage(dir, parts.length ? './' + parts.join('/') : '.'); if (!f) throw new Error(`${spec} from ${from}: no such file`); return f; }
    if (d === path.dirname(d)) throw new Error(`${spec} from ${from}: no such package`);
    d = path.dirname(d);
  }
}
// three-stdlib's index names 200 files: a bundle gets only those whose names it takes
const barrels = {};
function barrel(file) {
  return barrels[file] ??= (() => {
    const map = {};
    for (const m of read(file).matchAll(/(?:import|export)\s*\{([^}]*)\}\s*from\s*"([^"]+)"/g))
      for (const n of m[1].split(',')) { const [a, b] = n.trim().split(/\s+as\s+/); if (a) map[b || a] = [m[2], a]; }
    return map;
  })();
}
const BARRELS = ['three-stdlib'];
const splitBarrels = file => ({ types: t }) => ({
  visitor: {
    ImportDeclaration(p) {
      if (!BARRELS.includes(p.node.source.value)) return;
      const index = resolve(p.node.source.value, file), map = barrel(index);
      p.replaceWithMultiple(p.node.specifiers.map(s => {
        const to = map[s.imported.name];
        if (!to) throw new Error(`${s.imported.name} isn't in ${index}`);
        return t.importDeclaration([t.importSpecifier(s.local, t.identifier(to[1]))], t.stringLiteral(path.resolve(path.dirname(index), to[0])));
      }));
    },
  },
});
/// `code`: the entry's text; `swap`: files by the end of their path, given another; `global`: the name it sets
function bundle(name, global, code, { swap = {}, inside = [] } = {}) {
  const entry = path.join(here, `(${name}).jsx`), ids = new Map(), mods = [], used = new Set();
  const add = file => {
    if (ids.has(file)) return ids.get(file);
    const id = ids.size; ids.set(file, id);
    if (file === 'empty') { mods[id] = ''; return id; }
    if (file !== entry && file.includes('node_modules')) used.add(homeOf(file).split('node_modules/').pop());
    let text = file === entry ? code : read(file);
    // a package's two builds: the one for use
    const two = text.match(/process\.env\.NODE_ENV\s*===?\s*['"]production['"]\)\s*\{\s*module\.exports = (require\([^)]*\))/);
    if (two && text.length < 3000) text = `module.exports = ${two[1]};`;
    if (file.endsWith('.json')) { mods[id] = `module.exports=${JSON.stringify(JSON.parse(text))}`; return id; }
    const own = !file.includes('node_modules');
    const js = Babel.transform(text, {
      filename: file, babelrc: false, configFile: false, compact: true, comments: false, minified: true, sourceType: 'unambiguous',
      presets: own ? [['react', { runtime: 'classic' }]] : [], plugins: [splitBarrels(file), 'transform-modules-commonjs'],
    }).code;
    mods[id] = js.replace(/\bimport\.meta\b/g, `({env:{MODE:"production"},url:""})`).replace(/\brequire\(("[^"]+"|'[^']+')\)/g, (_, q) => {
      const spec = q.slice(1, -1);
      if (spec in EXTERNAL && !inside.includes(spec)) return `(${EXTERNAL[spec]})`;
      let to = resolve(spec, file);
      for (const end in swap) if (to.endsWith(end)) to = path.join(here, swap[end]);
      return `require(${add(to)})`;
    });
    return id;
  };
  add(entry);
  const text = `/* LocalLM: ${[...used].sort().join(', ')} joined into one script (qt/vendor/more-src/build.cjs); licences in qt/vendor/licenses */
(function(){var process={env:{NODE_ENV:"production"}},global=globalThis;
var lpJsx={Fragment:globalThis.React&&React.Fragment,jsx:function(t,p,k){return React.createElement(t,k===undefined?p:Object.assign({},p,{key:k}))}};lpJsx.jsxs=lpJsx.jsxDEV=lpJsx.jsx;
var lpChart=globalThis.Chart&&new Proxy({},{get:function(_,k){return k==="__esModule"?true:k==="Chart"||k==="default"?Chart:Chart[k]}});
var done={},all=[${mods.map(m => `function(module,exports,require){${m}\n}`).join(',\n')}];
function require(i){if(done[i])return done[i].exports;var m=done[i]={exports:{}};all[i].call(m.exports,m,m.exports,require);return m.exports}
globalThis.${global}=require(0);})();\n`;
  new vm.Script(text, { filename: name });
  write(name, text);
  console.log(name, Math.round(text.length / 1024) + ' KB', mods.length, 'files');
  bundled.push([name, [...used].sort()]);
}
const bundled = [];

// ---------------------------------------------------------------- the files taken as they are
const copy = (name, from, after = '') => write(name, pkg(from).replace(/\n?\/\/# sourceMappingURL=.*\s*$/, '\n') + after);
copy('pixi.js', 'pixi.js/dist/pixi.min.js');
copy('pixi7.js', 'pixi7/dist/pixi.min.js');
copy('phaser.js', 'phaser/dist/phaser.min.js');
copy('p5.js', 'p5/lib/p5.min.js');
copy('matter.js', 'matter-js/build/matter.min.js');
copy('tone.js', 'tone/build/Tone.js');
copy('howler.js', 'howler/dist/howler.min.js');
copy('anime.js', 'animejs/dist/bundles/anime.umd.min.js');
copy('anime3.js', 'anime3/lib/anime.min.js');
copy('motion.js', 'framer-motion/dist/dom.js');
copy('framer-motion.js', 'framer-motion/dist/framer-motion.js', '\n;globalThis.FramerMotion=globalThis.Motion;\n');
copy('confetti.js', 'canvas-confetti/dist/confetti.browser.js');
copy('echarts.js', 'echarts/dist/echarts.min.js');
copy('plotly.js', 'plotly.js-basic-dist-min/plotly-basic.min.js');
copy('chartjs-adapter-date-fns.js', 'chartjs-adapter-date-fns/dist/chartjs-adapter-date-fns.bundle.min.js', '\n;globalThis.lpChartDates=true;\n');
copy('chartjs-plugin-datalabels.js', 'chartjs-plugin-datalabels/dist/chartjs-plugin-datalabels.min.js');
const LOCALES = ['de', 'fr', 'es', 'it', 'nl', 'pt', 'pt-BR', 'en-GB', 'pl', 'sv', 'da', 'ja', 'zh-CN', 'ru', 'tr', 'uk'];
write('date-fns.js', [pkg('date-fns/cdn.min.js'), ...LOCALES.map(l => pkg(`date-fns/locale/${l}/cdn.min.js`))].map(t => t.replace(/\/\/# sourceMappingURL=.*/, '')).join('\n'));
// `new Vue({ el, data })`, version 2's way
copy('vue.js', 'vue/dist/vue.global.prod.js', `
;(function(){var V=globalThis.Vue=Vue;function Old(o){o=o||{};var el=o.el,d=o.data;if(d&&typeof d!=="function")o=Object.assign({},o,{data:function(){return d}});
var app=V.createApp(o);Old._parts.forEach(function(p){app.component(p[0],p[1])});var vm=el?app.mount(el):{$mount:function(e){return app.mount(e)}};return vm}
Old._parts=[];Object.assign(Old,V);Old.component=function(n,c){if(c&&c.data&&typeof c.data!=="function"){var d=c.data;c.data=function(){return d}}Old._parts.push([n,c])};globalThis.Vue=Old})();
`);
copy('alpine.js', 'alpinejs/dist/cdn.min.js');
// (`marked(text)`, the way before version 4)
copy('marked.js', 'marked/marked.min.js', '\n;(function(m){if(m&&typeof m!=="function")globalThis.marked=Object.assign(function(t,o){return m.parse(t,o)},m)})(globalThis.marked);\n');
copy('markdown-it.js', 'markdown-it/dist/markdown-it.min.js');
// (its icons' stylesheet comes with the page, `pages.rs`: a link it makes itself would go to a CDN)
write('easymde.js', pkg('easymde/dist/easymde.min.js').replace(/https:\/\/maxcdn[^"]+/, 'data:text/css,'));
copy('easymde.css', 'easymde/dist/easymde.min.css');
for (const v of ['', '-light', '-dark']) copy(`github-markdown${v}.css`, `github-markdown-css/github-markdown${v}.css`);
copy('dompurify.js', 'dompurify/dist/purify.min.js');
copy('hljs.js', '@highlightjs/cdn-assets/highlight.min.js', '\n;globalThis.hljs=hljs;\n');
const STYLES = ['default', 'github', 'github-dark', 'atom-one-dark', 'atom-one-light', 'monokai', 'vs2015', 'vs', 'nord', 'tokyo-night-dark'];
for (const s of STYLES) copy(`hljs/${s}.css`, `@highlightjs/cdn-assets/styles/${s}.min.css`);
write('katex.js', [pkg('katex/dist/katex.min.js'), pkg('katex/dist/contrib/auto-render.min.js')].join('\n;\n'));
write('katex/katex.css', pkg('katex/dist/katex.min.css').replace(/,url\(fonts\/[^)]*\.(?:woff|ttf)\) format\("[a-z]+"\)/g, ''));
for (const f of fs.readdirSync(path.join(nm, 'katex/dist/fonts')).filter(f => f.endsWith('.woff2'))) write('katex/fonts/' + f, fs.readFileSync(path.join(nm, 'katex/dist/fonts', f)));
copy('lodash.js', 'lodash/lodash.min.js');
write('dayjs.js', [pkg('dayjs/dayjs.min.js'), ...fs.readdirSync(path.join(nm, 'dayjs/plugin')).filter(f => f.endsWith('.js')).map(f => pkg('dayjs/plugin/' + f))].join('\n;'));
copy('moment.js', 'moment/min/moment.min.js');
copy('math.js', 'mathjs/lib/browser/math.js');
copy('papaparse.js', 'papaparse/papaparse.min.js');
copy('xlsx.js', 'xlsx/dist/xlsx.core.min.js');
// (`new jsPDF()` without `window.jspdf`, the older way, and tables)
write('jspdf.js', pkg('jspdf/dist/jspdf.umd.min.js') + '\n;globalThis.jsPDF=globalThis.jspdf.jsPDF;\n' + pkg('jspdf-autotable/dist/jspdf.plugin.autotable.min.js') + '\n;globalThis.jspdf.autoTable=function(doc,o){return doc.autoTable(o)};\n');
copy('html2canvas.js', 'html2canvas/dist/html2canvas.min.js');
copy('jszip.js', 'jszip/dist/jszip.min.js');
copy('file-saver.js', 'file-saver/dist/FileSaver.min.js');
copy('sortable.js', 'sortablejs/Sortable.min.js');
const png = f => 'data:image/png;base64,' + fs.readFileSync(path.join(nm, 'leaflet/dist/images', f)).toString('base64');
copy('leaflet.js', 'leaflet/dist/leaflet.js', `
;L.Icon.Default.imagePath="";L.Icon.Default.mergeOptions({iconUrl:"${png('marker-icon.png')}",iconRetinaUrl:"${png('marker-icon-2x.png')}",shadowUrl:"${png('marker-shadow.png')}"});
`);
for (const f of ['marker-icon.png', 'marker-icon-2x.png', 'marker-shadow.png']) write('leaflet/' + f, fs.readFileSync(path.join(nm, 'leaflet/dist/images', f)));
write('leaflet.css', pkg('leaflet/dist/leaflet.css').replace(/url\(images\/([^)]+)\)/g, (_, f) => `url(${png(f)})`));

// ---------------------------------------------------------------- the ones joined
bundle('cannon.js', 'CANNON', 'module.exports = require("cannon-es");');
bundle('react-chartjs-2.js', 'lpReactChart', 'module.exports = require("react-chartjs-2");');
bundle('zustand.js', 'lpZustand', `
const z = require("zustand"), m = require("zustand/middleware"), s = require("zustand/shallow"), t = require("zustand/traditional");
module.exports = Object.assign({}, m, s, t, z, { default: z.create, __esModule: true });`);
bundle('alpine-module.js', 'lpAlpine', 'module.exports = require("alpinejs").default;');
bundle('clsx.js', 'clsx', 'const c = require("clsx"); module.exports = Object.assign(c.clsx, { clsx: c.clsx });');
bundle('tailwind-merge.js', 'lpTwMerge', 'module.exports = require("tailwind-merge");');
bundle('cva.js', 'lpCva', 'module.exports = require("class-variance-authority");');
bundle('uuid.js', 'uuid', 'module.exports = Object.assign({}, require("uuid")); globalThis.uuidv4 = module.exports.v4;');
bundle('ui.js', 'lpUi', read(path.join(here, 'ui.jsx')));
bundle('router.js', 'ReactRouterDOM', read(path.join(here, 'router.js')));
bundle('qrcode.js', 'QRCode', read(path.join(here, 'qrcode.js')));
bundle('react-markdown.js', 'lpMarkdown', read(path.join(here, 'react-markdown.jsx')));
bundle('syntax-highlighter.js', 'lpSyntax', read(path.join(here, 'syntax-highlighter.jsx')));
bundle('fiber.js', 'lpFiber', 'module.exports = require("@react-three/fiber");', { inside: ['@react-three/fiber'] });
bundle('drei.js', 'lpDrei', read(path.join(here, 'drei.jsx')), { swap: { '/core/Environment.js': 'environment.jsx' } });

// three's add-ons: one script over the page's THREE; each add-on's own address re-exports its part
const ADDONS = `controls/OrbitControls controls/MapControls controls/FlyControls controls/FirstPersonControls controls/PointerLockControls
controls/TransformControls controls/DragControls controls/TrackballControls controls/ArcballControls
loaders/GLTFLoader loaders/OBJLoader loaders/MTLLoader loaders/STLLoader loaders/SVGLoader loaders/FontLoader loaders/RGBELoader loaders/PLYLoader
exporters/GLTFExporter exporters/STLExporter exporters/OBJExporter
geometries/TextGeometry geometries/RoundedBoxGeometry geometries/ConvexGeometry geometries/ParametricGeometry geometries/DecalGeometry
utils/BufferGeometryUtils utils/SkeletonUtils math/ConvexHull math/ImprovedNoise math/SimplexNoise math/MeshSurfaceSampler
postprocessing/EffectComposer postprocessing/RenderPass postprocessing/ShaderPass postprocessing/UnrealBloomPass postprocessing/OutputPass
postprocessing/OutlinePass postprocessing/FilmPass postprocessing/GlitchPass postprocessing/BokehPass postprocessing/AfterimagePass
postprocessing/SMAAPass postprocessing/SSAOPass postprocessing/Pass postprocessing/DotScreenPass
shaders/CopyShader shaders/FXAAShader shaders/RGBShiftShader shaders/VignetteShader shaders/GammaCorrectionShader shaders/LuminosityHighPassShader
renderers/CSS2DRenderer renderers/CSS3DRenderer environments/RoomEnvironment
objects/Sky objects/Water objects/Reflector objects/Lensflare lines/Line2 lines/LineGeometry lines/LineMaterial lines/LineSegments2
libs/stats.module libs/lil-gui.module.min webxr/VRButton`.split(/\s+/);
const names = {};
for (const a of ADDONS) {
  const src = pkg(`three/examples/jsm/${a}.js`);
  const list = [...src.matchAll(/\bexport\s*\{([^}]*)\}/g)].flatMap(m => m[1].split(',').map(s => s.trim().split(/\s+as\s+/).pop()).filter(Boolean));
  if (/\bexport default/.test(src)) list.push('default');
  for (const m of src.matchAll(/^export (?:class|function|const) (\w+)/gm)) list.push(m[1]);
  names[a] = [...new Set(list)];
  if (!names[a].length) throw new Error(a + ': no exports');
}
bundle('three-addons.js', 'lpThreeAddons', `const parts = {${ADDONS.map(a => `get ${JSON.stringify(a)}() { return require("three/examples/jsm/${a}.js"); }`).join(',')}}; module.exports = parts;`);
for (const f of ['helvetiker_regular', 'helvetiker_bold']) write(`three/fonts/${f}.typeface.json`, JSON.stringify(JSON.parse(pkg(`three/examples/fonts/${f}.typeface.json`))));
fs.rmSync(path.join(out, 'three/addons'), { recursive: true, force: true });
for (const a of ADDONS) {
  const n = names[a];
  write(`three/addons/${a}.js`, ['import "/lib/esm/three.js";', 'if (!globalThis.lpThreeAddons) await __lpScript("/lib/three-addons.js");',
    `const lib = globalThis.lpThreeAddons[${JSON.stringify(a)}];`, ...n.map(x => x === 'default' ? 'export default lib.default;' : `export const ${x} = lib.${x};`)].join('\n') + '\n');
}

// ---------------------------------------------------------------- for `import`: the members of each global
// Read by running each script against a page that isn't one: whatever it asks for is there and does nothing.
const nothing = () => { const p = new Proxy(function () {}, { get: (t, k) => k === Symbol.toPrimitive ? () => 0 : k === Symbol.iterator ? function* () {} : k === 'length' ? 0 : k === 'prototype' ? t.prototype : k === 'then' ? undefined : p, set: () => true, apply: () => p, construct: () => p, has: () => true }); return p; };
const page = () => {
  const c = { console: { log() {}, warn() {}, error() {}, info() {} }, setTimeout: () => 0, clearTimeout() {}, setInterval: () => 0, clearInterval() {}, queueMicrotask() {}, requestAnimationFrame: () => 0, cancelAnimationFrame() {},
    performance, TextEncoder, TextDecoder, URL, Blob, AbortController, Event, EventTarget, structuredClone, crypto, atob, btoa, addEventListener() {}, removeEventListener() {}, matchMedia: () => nothing(), getComputedStyle: () => nothing() };
  c.window = c.self = c.globalThis = c.top = c.parent = c;
  c.document = nothing(); c.location = { href: 'http://x/', protocol: 'http:', search: '', hash: '', hostname: 'x', pathname: '/' };
  c.screen = { width: 1, height: 1 }; c.history = {}; c.localStorage = {}; c.navigator = { userAgent: 'Chrome/120', platform: 'Linux', language: 'en', languages: ['en'], maxTouchPoints: 0, vendor: '', mediaDevices: undefined };
  for (const n of ['HTMLElement', 'Element', 'Node', 'SVGElement', 'HTMLCanvasElement', 'HTMLImageElement', 'HTMLVideoElement', 'Image', 'CanvasRenderingContext2D', 'WebGLRenderingContext', 'WebGL2RenderingContext', 'MutationObserver', 'ResizeObserver', 'IntersectionObserver', 'XMLHttpRequest', 'Audio', 'AudioContext', 'DocumentFragment', 'HTMLTemplateElement', 'NamedNodeMap', 'HTMLFormElement', 'DOMParser', 'FileReader', 'CustomEvent', 'PointerEvent', 'MouseEvent', 'KeyboardEvent', 'Worker', 'AudioParam', 'AudioNode', 'AudioBuffer', 'GPUShaderStage', 'ImageData', 'ShadowRoot', 'Path2D'])
    c[n] = class { static [Symbol.hasInstance]() { return false; } };
  return vm.createContext(c);
};
// the same from a package's modules, for one that needs a real page to run
const exportsOf = file => {
  const src = read(file), at = s => resolve(s, file), list = [];
  for (const m of src.matchAll(/^export \* from "([^"]+)"/gm)) list.push(...exportsOf(at(m[1])));
  for (const m of src.matchAll(/^export (?:class|function|const|let|var) (\w+)/gm)) list.push(m[1]);
  for (const m of src.matchAll(/^export (?:\* as (\w+) from|\{([^}]*)\})/gm)) list.push(...m[1] ? [m[1]] : m[2].split(',').map(s => s.trim().split(/\s+as\s+/).pop()));
  return list.filter(Boolean);
};
const MODULES = { tone: 'tone/build/esm/index.js' };
const LIBS = JSON.parse(read(path.join(here, 'libs.json')));
const ident = n => /^[A-Za-z_$][\w$]*$/.test(n) && !['default', 'length', 'name', 'prototype', 'arguments', 'caller', 'function', 'typeof', 'null', 'delete', 'var', 'void', 'in', 'new', 'if', 'for', 'return', 'lib', 'true', 'false', 'this', 'import', 'isNaN', 'undefined', 'with', 'eval'].includes(n);
const base = { react: 'react.js', 'react-dom': 'react-dom.js', three: 'three.js', chart: 'chart.js' };
const load = (ctx, name) => {
  if (ctx['#' + name]) return; ctx['#' + name] = true;
  for (const n of (LIBS[name] || {}).needs || []) load(ctx, n);
  const f = base[name] ? path.join(vendor, base[name]) : path.join(out, name + '.js');
  vm.runInContext(read(f), ctx, { filename: name });
};
fs.rmSync(path.join(out, 'esm'), { recursive: true, force: true });
for (const [name, l] of Object.entries(LIBS)) {
  let members = l.names || [];
  if (MODULES[name]) members = [...new Set(exportsOf(path.join(nm, MODULES[name])))];
  else if (!l.names) {
    const ctx = page();
    load(ctx, name);
    const g = vm.runInContext(`globalThis.${l.global}`, ctx);
    members = [...new Set([...Object.keys(g), ...typeof g === 'function' ? Object.getOwnPropertyNames(g) : []])];
    if (l.global === 'lpDrei' || l.global === 'lpFiber') members = [...new Set(members)];
  }
  members = members.filter(ident);
  const needs = (l.needs || []).map(n => `import "/lib/esm/${n}.js";`);
  write(`esm/${name}.js`, [...needs, `if (!globalThis.${l.global}) await __lpScript("/lib/${name}.js");`, `const lib = globalThis.${l.global};`,
    l.names ? '' : 'export default lib.default === undefined ? lib : lib.default;', ...l.names ? members.map(n => `export const ${n} = globalThis.${n};`).concat('export default lib;') : members.map(n => `export const ${n} = lib.${n};`), l.also || ''].filter(Boolean).join('\n') + '\n');
  if (!members.length && !l.none) throw new Error(name + ': no names');
  process.stdout.write(`${name}:${members.length} `);
}
console.log();
// a plugin with a name of its own; Alpine starts by itself as a script, and when told to as a module
for (const [name, l] of Object.entries(LIBS)) for (const [spec, member] of Object.entries(l.members || {}))
  write(`esm/${spec}.js`, `import "/lib/esm/${name}.js";\nconst it = globalThis.${l.global}.${member};\nexport default it;\nexport { it as ${member} };\n`);
write('esm/date-fns/locale.js', 'import "/lib/esm/date-fns.js";\nconst l = globalThis.dateFns.locale;\n' + ['enUS', ...LOCALES.map(x => x.replace('-', ''))].map(n => `export const ${n} = l.${n};`).join('\n') + '\n');
write('esm/alpine.js', read(path.join(out, 'esm/alpine-module.js')).replace('export const lpAlpine = globalThis.lpAlpine;', 'export const Alpine = lib;'));
fs.rmSync(path.join(out, 'esm/alpine-module.js'));
for (const f of fs.readdirSync(out, { recursive: true })) if (/^(esm|three.addons)/.test(f) && f.endsWith('.js')) Babel.transform(read(path.join(out, f)), { babelrc: false, configFile: false, sourceType: 'module', code: false });
// The licences: of every package joined here, and of every build copied with what it was built from.
const seen = new Set(), about = dir => JSON.parse(read(path.join(dir, 'package.json')));
const take = (name, deep) => {
  const dir = path.join(nm, name);
  if (seen.has(name) || !fs.existsSync(dir)) return;
  seen.add(name);
  if (deep) for (const d of Object.keys(about(dir).dependencies || {})) take(d, true);
};
for (const [, list] of bundled) list.forEach(n => take(n));
for (const n of copied) take(n, true);
for (const n of ['three', 'react', 'react-dom']) seen.delete(n); // (texts of their own, beside this one)
const texts = new Map(), none = [];
for (const name of [...seen].sort()) {
  const dir = path.join(nm, name), p = about(dir);
  const files = fs.readdirSync(dir).filter(f => /^(licen[cs]e|copying|notice)/i.test(f) && fs.statSync(path.join(dir, f)).isFile());
  const head = `${name} ${p.version}: ${typeof p.license === 'string' ? p.license : (p.license || (p.licenses || [])[0] || {}).type || 'see the text'}`;
  const text = files.map(f => read(path.join(dir, f)).trim()).join('\n\n');
  if (!text) none.push(`${head}; by ${typeof p.author === 'string' ? p.author : (p.author || {}).name || 'its contributors'}`);
  else texts.set(text, [...(texts.get(text) || []), head]);
}
fs.writeFileSync(path.join(__dirname, '../licenses/more.txt'), 'The libraries of vendor/more/, and the packages in them.\n\n'
  + [...texts].map(([t, who]) => '='.repeat(78) + '\n' + who.join('\n') + '\n' + '-'.repeat(78) + '\n' + t + '\n').join('\n')
  + '\n' + '='.repeat(78) + '\nPackages that carry no text of their own; the licence is the one their package names:\n' + none.join('\n') + '\n');
