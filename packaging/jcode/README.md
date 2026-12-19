# LLM Panel's jcode

LLM Panel runs jcode 1.11.5 with one small patch, `disable-project-mcp.patch`. It adds the
environment variable `JCODE_DISABLE_PROJECT_MCP`: while it is set, jcode ignores a project's own
MCP files (`.jcode/mcp.json`, `.mcp.json`, `.claude/mcp.json`). LLM Panel asks the user about
those servers and passes in only the ones the user turned on, through `$JCODE_HOME/mcp.json`.
Stock jcode has no such switch: it starts every server in those files as soon as a session opens
in the folder.

## Build

    packaging/jcode/build.sh

The first run downloads jcode's source and about 1,000 crates; the whole run took under 5 minutes on
the machine it was written on (28 cores, 12 jobs). The script:
1. clones the pinned tag into `~/local-llm/jcode/build/src` and checks it is the pinned commit;
2. applies the patch;
3. builds the way the official Linux release is built (same features, `JCODE_RELEASE_BUILD=1`),
   into `~/local-llm/jcode/build/target`;
4. runs jcode's MCP config tests, the patch's own test included;
5. checks the binary: the right version, and `jcode mcp list` with and without the switch;
6. leaves the result in `~/local-llm/jcode/build/out/`: `jcode-linux-x86_64` (jcode's launcher
   script), `jcode-linux-x86_64.bin` and `BUILD-INFO`.

It never touches `~/local-llm/jcode/dist/`, the jcode LLM Panel runs today. Set
`JCODE_BUILD_DIR` to build somewhere else. Unlike the official release, which is built for
glibc 2.17, this build needs the glibc of the machine that built it, or newer.

## Upgrading jcode

Change `TAG` and `COMMIT` in `build.sh`, check that the patch still applies
(`git -C ~/local-llm/jcode/build/src apply --check …/disable-project-mcp.patch`), then rebuild.

jcode is MIT-licensed, © Jeremy Huang (github.com/1jehuang/jcode). The patch and the launcher
script in `build.sh` come from jcode's code and are under the same licence.
