# Contributing

Issues and pull requests are welcome.

- Bugs: include the **diagnostic report** (Advanced → Copy diagnostic report; it has no names or secrets), your Windows version and what you expected.
- Code: run `cargo fmt`, `cargo clippy --all-targets`, `cargo test` in `desktop/`, and `selene src` + `stylua src` in `plugin/`. CI runs the same plus the plugin end-to-end test.
- Keep it light: no new dependencies or background work without a measurement in `docs/PERFORMANCE.md`.
- Privacy first: anything new that could leave the PC must be off by default, filtered in both the plugin and the app, and covered by a test.
- Luau style: PascalCase everywhere, typed parameters, guard clauses, `Trove` for cleanup, no comments except section headers.
