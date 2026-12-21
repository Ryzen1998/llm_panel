#!/usr/bin/env python3
"""Test only: puts the MCP page's made-up data into a fake HOME (refuses the real one): LLM Panel's
own list (~/local-llm/mcp.json), a project with its own .mcp.json as the most recent project, and
the settings of other apps (Claude Desktop, Claude Code, Cursor, VS Code), as in
design/screens/mcp*.png. Nothing here is a real server: the Check under test is a stand-in.

usage: mcp-seed.py HOME   (after `llm-panel-qt --demo-data`, which writes panel-state.json)
"""
import json, os, sys

home = os.path.abspath(sys.argv[1])
import pwd
real = pwd.getpwuid(os.getuid()).pw_dir
if os.path.realpath(home) == os.path.realpath(real) or not os.path.isdir(home):
    sys.exit("mcp-seed: give a fake HOME that exists, never the real one")

def write(rel, value):
    path = os.path.join(home, rel)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(json.dumps(value, indent=2) + "\n")

write("local-llm/mcp.json", {"mcpServers": {
    "filesystem": {"command": "npx", "args": ["-y", "@modelcontextprotocol/server-filesystem", "~/code"],
                   "env": {"NODE_OPTIONS": "--max-old-space-size=512"}},
    "sqlite": {"command": "uvx", "args": ["mcp-server-sqlite", "--db-path", "~/data/notes.db"]},
    "playwright": {"command": "npx", "args": ["-y", "@playwright/mcp@latest", "--headless"]},
    "github": {"command": "docker", "args": ["run", "-i", "--rm", "-e", "GITHUB_PERSONAL_ACCESS_TOKEN", "ghcr.io/github/github-mcp-server"],
               "env": {"GITHUB_PERSONAL_ACCESS_TOKEN": "made-up-test-token"}, "disabled": True},
}})

# the project, the most recent one in the settings
project = os.path.join(home, "code", "tollbooth")
write("code/tollbooth/.mcp.json", {"mcpServers": {
    "fetch": {"command": "uvx", "args": ["mcp-server-fetch"]},
    "postgres": {"command": "npx", "args": ["-y", "@modelcontextprotocol/server-postgres", "postgresql://localhost/tollbooth"]},
}})
state_path = os.path.join(home, "local-llm", "panel-state.json")
state = json.load(open(state_path)) if os.path.exists(state_path) else {}
state["recent"] = [project] + [p for p in state.get("recent", []) if p != project]
write("local-llm/panel-state.json", state)

# other apps on this "machine"
write(".config/Claude/claude_desktop_config.json", {"mcpServers": {
    "filesystem": {"command": "npx", "args": ["-y", "@modelcontextprotocol/server-filesystem", "~/code"]},
    "brave-search": {"command": "npx", "args": ["-y", "@modelcontextprotocol/server-brave-search"]},
}})
write(".claude.json", {"numStartups": 3, "mcpServers": {
    "context7": {"type": "stdio", "command": "npx", "args": ["-y", "@upstash/context7-mcp"]},
    "playwright": {"type": "stdio", "command": "npx", "args": ["-y", "@playwright/mcp@latest", "--headless"]},
}})
write(".cursor/mcp.json", {"mcpServers": {"linear": {"url": "https://mcp.linear.app/sse"}}})
write(".config/Code/User/mcp.json", {"servers": {"memory": {"type": "stdio", "command": "npx", "args": ["-y", "@modelcontextprotocol/server-memory"]}}})
print("mcp-seed: wrote", home)
