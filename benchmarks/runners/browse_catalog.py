#!/usr/bin/env python3
"""Compare advertised MCP inputs, without calling any browser tools."""
import argparse
import json
import os
from pathlib import Path
import subprocess


def catalog(command, client):
    requests = [
        {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-03-26", "capabilities": {},
            "clientInfo": {"name": client, "version": "1"}}},
        {"jsonrpc": "2.0", "method": "notifications/initialized", "params": {}},
        {"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}},
    ]
    env = {k: v for k, v in os.environ.items() if not k.startswith("BROWSER_STATE_")}
    env["OPENCODE_BROWSER_AUTO_UPDATE"] = "off"
    result = subprocess.run(command, env=env, check=True, timeout=60, text=True,
                            input="".join(json.dumps(r) + "\n" for r in requests),
                            stdout=subprocess.PIPE)
    replies = [json.loads(line) for line in result.stdout.splitlines() if line.strip()]
    listing, = [r["result"] for r in replies if r.get("id") == 2]
    tools = {t["name"]: t["inputSchema"] for t in listing["tools"]}
    if not tools or listing.get("nextCursor") or len(tools) != len(listing["tools"]):
        raise ValueError(f"{command}: empty, paginated or duplicate tool list")
    return tools


def compare(original, facade):
    # Strip only our literal prefix, not any host-supplied server namespace.
    aliases = {k.removeprefix("browse_"): v for k, v in facade.items()
               if k.startswith("browse_")}
    changes = {}
    for name in sorted(original.keys() & aliases.keys()):
        upstream, local = original[name], aliases[name]
        a, b = upstream.get("properties", {}), local.get("properties", {})
        changes[name] = {
            "upstream_only": sorted(a.keys() - b.keys()),
            "local_only": sorted(b.keys() - a.keys()),
            "upstream_required": sorted(upstream.get("required", [])),
            "local_required": sorted(local.get("required", [])),
        }
    return {"without_alias": sorted(original.keys() - aliases.keys()),
            "aliases_without_counterpart": sorted(aliases.keys() - original.keys()),
            "shared_stems": changes}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=Path("target/debug/state-harness"))
    args = parser.parse_args()
    native = catalog([args.binary], "opencode")
    compat = catalog([args.binary, "--browse-compat"], "opencode")
    external = {client: catalog(["browse", "mcp"], client)
                for client in ("audit", "opencode")}
    print(json.dumps({
        "browse_version": subprocess.check_output(["browse", "--version"], text=True).strip(),
        "native": sorted(native), "compat": sorted(compat),
        "native_inputs_preserved": all(compat.get(k) == v for k, v in native.items()),
        "external": {client: sorted(tools) for client, tools in external.items()},
        "opencode_top_level_keys_only": compare(external["opencode"], compat),
    }, indent=2))


if __name__ == "__main__":
    main()
