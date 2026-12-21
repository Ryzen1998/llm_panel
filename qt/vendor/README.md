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

Three.js 0.159 is the last release with a plain-script build (`build/three.min.js`, which prints a
deprecation warning in the console). Pages that load three as a module get `esm/three.js`, which
re-exports that same build.

## `esm/`: the same libraries as modules

`import ... from "react"` (through the page's import map) and `<script type="module">` pages get these
small wrappers: each one runs the plain-script build above and re-exports what it defines, so a page
that mixes both ways shares one copy. They are generated:

```bash
node qt/vendor/gen-esm.cjs
```

`gen-esm.cjs` evaluates each build in a sandbox to learn its exports' names. Run it after changing a
library, then check the export lists in `esm/` before committing.

## Updating a library

1. Download the package's `.tgz` from the npm registry (ask first: it's a new download) and check its licence.
2. Copy the file named in the table over the one here, and its licence into `licenses/`.
3. Update this table (version and `sha256sum`), run `gen-esm.cjs`, and run the Qt app's tests:
   `cargo test --release -p llm-panel-qt`.
4. Open a page that uses the library in the Qt app's artifact pane (on a private display: CLAUDE.md, "Qt app").
