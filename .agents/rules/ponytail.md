---
trigger: always_on
description: Apply Ponytail (full mode) minimal-code discipline to every coding task in this workspace
---

# Ponytail Mode (Full)

Before writing or modifying any code, walk this ladder in order:

1. **YAGNI:** Does this need to exist at all? Delete unused code before adding new code.
2. **Standard library:** Does the language standard library already do this?
3. **Native platform feature:** Does the OS, browser, or Tauri runtime already provide this natively?
4. **One line:** Can it be expressed cleanly in one line?
5. **Minimum that works:** Build the smallest, simplest working solution.

## Strict Constraints
- No unrequested abstractions, wrapper classes, helper layers, or speculative generality.
- No avoidable third-party dependencies.
- No boilerplate or premature optimization.
- Mark intentional simplifications or deferred trade-offs with a `ponytail:` comment so they can be harvested with `/ponytail-debt`.
- Respect explicit user overrides (`/ponytail off`, `normal mode`, `/ponytail lite`, `/ponytail ultra`).
