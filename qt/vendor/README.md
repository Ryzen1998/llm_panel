# Libraries built into the Qt app's artifacts

Artifacts run offline, so the Qt app carries the libraries they usually load from a CDN and serves them
itself (`qt/src/assets.rs` embeds these files in the program). A page that asks for one of them by
its CDN address gets this copy (`qt/src/pages.rs` rewrites the address); anything else fails to
load, and the artifact pane says the page tried to reach the network. (These came from the egui app's
artifact viewer, `viewer/`, removed on 2026-12-21.)

Each file is the package's own build, unchanged, from the npm registry
(`https://registry.npmjs.org/<package>/-/<name>-<version>.tgz`). Licences are in `licenses/`.

| File | Package | Version | File in the package | Licence | sha256 |
|---|---|---|---|---|---|
| `react.js` | react | 18.3.1 | `umd/react.production.min.js` | MIT | `d949f1c3687aedadcedac85261865f29b17cd273997e7f6b2bfc53b2f9d4c4dd` |
| `react-dom.js` | react-dom | 18.3.1 | `umd/react-dom.production.min.js` | MIT | `35f4f974f4b2bcd44da73963347f8952e341f83909e4498227d4e26b98f66f0d` |
| `babel.js` | @babel/standalone | 8.1.9 | `babel.min.js` | MIT | `a06714b223a6befb6e22a0200b942499f215a17b6fd089192187413ce09e235a` |
| `chart.js` | chart.js | 4.6.3 | `dist/chart.umd.min.js` | MIT | `aa7281a46b2bee72d57d87f710ff7d4e085b6c44681b0eb79556dd2513c96ea8` |
| `d3.js` | d3 | 7.9.2 | `dist/d3.min.js` | ISC | `912111098ea99503a6f4967361d2bbdc9dbf58cf9c678c8e27e5b02d1a07f0c1` |
| `mermaid.js` | mermaid | 13.0.0 | `dist/mermaid.min.js` | MIT (bundled code: `licenses/mermaid-third-party-notices.txt`) | `bf855332d909c8a5ec994c173e012110dea009ff1fc5d562cd736a76d4971bc5` |
| `tailwind.js` | @tailwindcss/browser | 4.3.5 | `dist/index.global.js` | MIT | `2d0753619d37bb4452761b874ffc6ae6429e9e051eb26f44c5ac83c7362fc7b1` |
| `three.js` | three | 0.159.0 | `build/three.min.js` | MIT | `7b1c5d75b28d9de15042e2b374f83566d8c7146697af8fdeb4558b0fb528a585` |
| `three/addons/controls/OrbitControls.js` | three | 0.159.0 | `examples/jsm/controls/OrbitControls.js` | MIT | `bda052b288b0ff16339a92728b99b3c21733109089bf7456f9010c56bee6ab53` |
| `three/addons/controls/PointerLockControls.js` | three | 0.159.0 | `examples/jsm/controls/PointerLockControls.js` | MIT | `b6ac6e2331d02fc877c49727c879b3f78e974dc56f43f2fcb89b03230e1f52ca` |
| `recharts.js` | recharts | 2.15.4 | `umd/Recharts.js` | MIT (bundled code: `licenses/recharts-third-party-notices.txt`) | `7eaf8c65bba4d3b6847bd00011c359605b528b5cb12e13fce09180bfa7bd456f` |
| `prop-types.js` | prop-types (Recharts needs it) | 15.8.1 | `prop-types.min.js` | MIT | `e653471aba824786aee5dce1bcb5a86ed30c8518d346d2ace0460a5633a9cbdb` |
| `lucide.js` | lucide | 0.577.0 | `dist/umd/lucide.min.js` | ISC | `0d4402f4813c6ea9d57db2b1cd7af54864e1a49aea5f1873635ed5a819df904b` |
| `lucide-react.js` | lucide-react | 0.577.0 | `dist/umd/lucide-react.min.js` | ISC | `6c2e34e517072603f1133cf79383063d3c5ed98fbfb4f809a6ccc3c17df8fbe5` |
| `jquery.js` | jquery | 3.8.0 | `dist/jquery.min.js` | MIT | `42c9beb67d11f78edb63796d0d9bfb074d0fc1a20b47ad72fcb7fb0f3dc6a6fe` |
| `bootstrap.js` | bootstrap | 5.3.9 | `dist/js/bootstrap.bundle.min.js (with Popper)` | MIT | `4ad2ad30a7df1fa0a615c4cfeb1aeffbe92019a8dff0262c99464acbd56dca5c` |
| `bootstrap.css` | bootstrap | 5.3.9 | `dist/css/bootstrap.min.css` | MIT | `9caac977a0af0c2229abd397eee3345899c4020da2a1a0b711c1cc543fe3719d` |
| `fa/css/all.css` | @fortawesome/fontawesome-free | 6.7.2 | `css/all.min.css` | MIT (code), CC BY 4.0 (icons), OFL 1.1 (fonts) | `74005d7c17d4a02f2f25404ec0655d9bc2fdaa53166874c87d7b7eec69d9088a` |
| `fa/css/v4-shims.css` | @fortawesome/fontawesome-free | 6.7.2 | `css/v4-shims.min.css` | as above | `6650a50d8591259400ed356b424ff4fe633bc0d1fc7be58e17c78fbb1312a707` |
| `fa/webfonts/fa-brands-400.woff2` | @fortawesome/fontawesome-free | 6.7.2 | `webfonts/fa-brands-400.woff2` | as above | `d7236a19bf23cbb2027280e8f51dc99d6c45976a2ed60de73382b034b18a2b68` |
| `fa/webfonts/fa-regular-400.woff2` | @fortawesome/fontawesome-free | 6.7.2 | `webfonts/fa-regular-400.woff2` | as above | `e3456d1283b9d75337a773dfd147bf908fd02c01b4bf48576d8603a69b13cbe5` |
| `fa/webfonts/fa-solid-900.woff2` | @fortawesome/fontawesome-free | 6.7.2 | `webfonts/fa-solid-900.woff2` | as above | `aa75998623a391e61c6901794ace832e3ecdd288b56d608f21bea0411acc0b8e` |
| `fa/webfonts/fa-v4compatibility.woff2` | @fortawesome/fontawesome-free | 6.7.2 | `webfonts/fa-v4compatibility.woff2` | as above | `0ce9033c69dc714f5f45ef9bf17d55e4c46bcdfad6799a4e92b38e7781bf86bd` |

Three.js 0.159 is the last release with a plain-script build (`build/three.min.js`, which prints a
deprecation warning in the console). Pages that load three as a module get `esm/three.js`, which
re-exports that same build.

The packages from Recharts on came on 2026-12-22, each `.tgz` checked against the registry's sha512.

- Lucide 0.577 is the last 0.x: it still has the brand icons (Github, Twitter) and the older names models write.
- Recharts 2 goes with React 18 and takes React and prop-types from the page (`assets.rs`, `made`): one React.
- Bootstrap 5 also serves pages for Bootstrap 3 and 4 (`src/bootstrap4.js`, `src/bootstrap4.css`: their
  `data-toggle` and the classes that were renamed). Beside Tailwind its rules lie in a layer under Tailwind's.
- Font Awesome 6 with its v4 names also serves pages for 4 and 5, and the "kit" script addresses.

## `esm/`: the same libraries as modules

`import ... from "react"` (through the page's import map) and `<script type="module">` pages get these
small wrappers: each one runs the plain-script build above and re-exports what it defines, so a page
that mixes both ways shares one copy. They are generated:

```bash
node qt/vendor/gen-esm.cjs
```

`gen-esm.cjs` evaluates each build in a sandbox to learn its exports' names. Run it after changing a
library, then check the export lists in `esm/` before committing.

## `more/`: the wider libraries (2026-12-22)

Three.js add-ons, React Three Fiber and drei, Pixi, Phaser, p5, charts, Vue, Markdown, office files and the rest. They're made
by `more-src/build.cjs` from the npm packages pinned in `more-src/package.json` and `package-lock.json` (each checked against
the registry's sha512 as it came). `qt/build.rs` packs each file into the program, and it's unpacked each time a page asks for it.

- `more-src/libs.json` says which package names mean which library, what each needs first, and the name it sets. The app
  (`src/libs.rs`) and the script read the same table.
- Copied as their projects build them where there is such a build; the others are joined by the script with this folder's
  Babel, no package's own script is run. React and three always come from the page: one of each.
- Ours, under the names pages use: `ui.jsx` (shadcn/ui's components, no Radix), `syntax-highlighter.jsx` (on highlight.js),
  `router.js` (every router keeps its place in memory), `qrcode.js` (qrcodejs's way and node-qrcode's), drei's `Text` (drawn on
  a canvas) and `Environment` (three's lit room for every preset): drei's own fetch from a CDN.
- `pixi7.js` and `anime3.js` serve pages written the older way (`libs::older`).
- Left out: GSAP (its licence says nothing that allows shipping it inside a program), what needs three-mesh-bvh in drei
  (0.7.8 is marked as not matching three 0.159), Plotly's 3D and maps (the basic build), p5.sound.
- p5.js is LGPL 2.1: the file is the project's own build, unchanged; its source is github.com/processing/p5.js, tag v1.11.13.
- Licences: `licenses/more.txt`, written by the script.

```bash
node qt/vendor/more-src/build.cjs FOLDER   # FOLDER has node_modules, from `npm ci --ignore-scripts` with the two files
```

- @highlightjs/cdn-assets 11.13.0
- @react-three/drei 9.122.0
- @react-three/fiber 8.18.0
- alpinejs 3.17.6
- anime3 npm:animejs@3.2.2
- animejs 4.5.0
- cannon-es 0.20.0
- canvas-confetti 1.9.4
- chart.js 4.6.3
- chartjs-adapter-date-fns 3.0.0
- chartjs-plugin-datalabels 2.2.0
- class-variance-authority 0.7.1
- clsx 2.1.1
- date-fns 3.6.0
- dayjs 1.11.23
- dompurify 3.5.2
- easymde 2.20.0
- echarts 5.6.0
- file-saver 2.0.5
- framer-motion 12.43.0
- github-markdown-css 5.8.1
- howler 2.2.4
- html2canvas 1.4.1
- jspdf 2.5.2
- jspdf-autotable 3.8.4
- jszip 3.10.2
- katex 0.16.47
- leaflet 1.9.4
- lodash 4.18.1
- markdown-it 14.1.0
- marked 15.0.12
- mathjs 13.2.3
- matter-js 0.20.0
- moment 2.31.0
- p5 1.11.13
- papaparse 5.7.2
- phaser 3.90.0
- pixi.js 8.24.0
- pixi7 npm:pixi.js@7.4.3
- plotly.js-basic-dist-min 2.35.3
- qrcode 1.5.4
- react 18.3.1
- react-chartjs-2 5.3.1
- react-dom 18.3.1
- react-markdown 9.0.3
- react-router-dom 6.30.6
- rehype-katex 7.0.1
- remark-gfm 4.0.1
- remark-math 6.0.0
- sortablejs 1.15.7
- tailwind-merge 2.6.2
- three 0.159.0
- tone 15.5.87
- uuid 11.1.1
- vue 3.5.48
- xlsx 0.18.5
- zustand 4.5.7

## Updating a library

1. Download the package's `.tgz` from the npm registry (ask first: it's a new download) and check its licence.
2. Copy the file named in the table over the one here, and its licence into `licenses/`.
3. Update this table (version and `sha256sum`), run `gen-esm.cjs`, and run the Qt app's tests:
   `cargo test --release -p llm-panel-qt`.
4. Open a page that uses the library in the Qt app's artifact pane (on a private display: CLAUDE.md, "Qt app").
