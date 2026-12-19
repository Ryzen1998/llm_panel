# LLM Panel's jcode

LLM Panel runs jcode 1.11.5 with two small patches. Each adds an environment variable, and jcode
behaves as upstream while it is unset. LLM Panel sets both.

- `disable-project-mcp.patch`, `JCODE_DISABLE_PROJECT_MCP`: jcode ignores a project's own MCP
  files (`.jcode/mcp.json`, `.mcp.json`, `.claude/mcp.json`). LLM Panel asks the user about those
  servers and passes in only the ones the user turned on, through `$JCODE_HOME/mcp.json`. Stock
  jcode has no such switch: it starts every server in those files as soon as a session opens in
  the folder.
- `optional-future-work.patch`, `JCODE_OPTIONAL_FUTURE_WORK`: completing the last todo without
  `future_work` counts as `future_work: []`. Stock jcode refuses the completion and asks for a
  retry, and the local model can retry that forever, so a finished task ended without an answer.

## Build

    packaging/jcode/build.sh

The first run downloads jcode's source and about 1,000 crates; the whole run took under 5 minutes on
the machine it was written on (28 cores, 12 jobs). The script:
1. clones the pinned tag into `~/local-llm/jcode/build/src` and checks it is the pinned commit;
2. applies the patches;
3. builds the way the official Linux release is built (same features, `JCODE_RELEASE_BUILD=1`),
   into `~/local-llm/jcode/build/target`;
4. runs jcode's MCP config and todo-review tests, the patches' own tests included;
5. checks the binary: the right version, and `jcode mcp list` with and without the switch;
6. leaves the result in `~/local-llm/jcode/build/out/`: `jcode-linux-x86_64` (jcode's launcher
   script), `jcode-linux-x86_64.bin`, jcode's `LICENSE` and `BUILD-INFO` (what was built, and
   last the two files' SHA-256 sums the way `sha256sum` writes them).

The script never touches `~/local-llm/jcode/dist/`. Set `JCODE_BUILD_DIR` to build somewhere
else. Unlike the official release, which is built for glibc 2.17, this build needs the glibc of
the machine that built it, or newer.

## How it reaches LLM Panel

`~/local-llm/build-bundle.sh` packs `out/` into the bundle as `llm-panel-rtx50/jcode/`, beside
the panel's binary, and installing the panel copies it beside `~/local-llm/bin/llm-panel`.
When the Code screen starts jcode, it looks for this build beside its own binary, then in
`~/local-llm/jcode/build/out/`. If the build there isn't the one in `~/local-llm/jcode/dist/`
(compared by `BUILD-INFO`), it copies it in, checking both files against the sums, and only then
replaces `dist/` (whole, in one rename). A build that fails the check is not used: the jcode
already installed stays, and the Install button downloads the official release instead. The
panel also checks at every start whether the jcode it runs can skip a project's own MCP files;
the official release can't, so with it a session in a project that names MCP servers starts
only once all of them are allowed.

## Upgrading jcode

Change `TAG` and `COMMIT` in `build.sh`, check that the patches still apply
(`git -C ~/local-llm/jcode/build/src apply --check …/<name>.patch`), then rebuild.

jcode is MIT-licensed, © Jeremy Huang (github.com/1jehuang/jcode). The patches and the launcher
script in `build.sh` come from jcode's code and are under the same licence.
