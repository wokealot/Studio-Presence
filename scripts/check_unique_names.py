#!/usr/bin/env python3
"""Fails when two instances in the same folder share a name.

Roblox resolves `script.Parent.Name` to whichever child it finds first, so a
clash silently picks the wrong instance. Reads a Rojo sourcemap.

    rojo sourcemap --include-non-scripts plugin/default.project.json | python3 scripts/check_unique_names.py
"""
import json
import sys


def walk(node, path, problems):
    seen = {}
    for child in node.get("children", []):
        name = child["name"]
        if name in seen:
            problems.append(f"{path}/{name}: {seen[name]} and {child['className']}")
        seen[name] = child["className"]
        walk(child, f"{path}/{name}", problems)


problems = []
tree = json.load(sys.stdin)
walk(tree, tree["name"], problems)
for problem in problems:
    print("duplicate name:", problem)
print("names are unique" if not problems else f"{len(problems)} clash(es)")
sys.exit(1 if problems else 0)
