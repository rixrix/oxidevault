# Rust and GPUI

## Crate boundaries

- Keep `oxidevault-core` independent of GPUI. Keep the `keepass` crate out of `oxidevault-app` and route all app vault access through `VaultService`.
- Before changing a core or service interface, read its callers and tests. Use the existing service or GPUI patterns for the affected flow.
- Pin `gpui-pre`, `gpui-pre-platform`, and `gpui-component` to exact versions. Before adding a dependency, record why it is needed, verify its permissive license, and get the maintainer's agreement.

## Rust conventions

- Prefer direct functions and early returns. Reuse an existing type or helper when its contract fits. Introduce a trait or generic abstraction when callers need distinct implementations or the boundary enforces an invariant.
- Explain why a check, ordering constraint or compatibility exception matters next to the relevant line. Include a requirement ID or upstream reference when that explains the choice. Remove comments that repeat the code. Use `//!` for module contracts and `///` for public items. Document failure conditions under `# Errors`, side effects on vault state, and any panic conditions. Use synthetic data in examples.
- Group imports in order with blank lines between groups: `std`, external crates, then `crate::` and `super::`. Let rustfmt sort each group. Put module imports together, keep conditional imports beside their attributes, and place test-only imports inside the test module. Use explicit imports. Glob exceptions are `use super::*` in test modules and the crate-root re-export.
- Return `Result` with the crate's `thiserror` types. In non-test code, use `unwrap()`, `expect()`, or `panic!` only where nearby code proves the invariant and a comment explains why it holds.
- Borrow inputs by default and take ownership when the function retains the value. Use enums or newtypes such as `EntryId` to enforce invariants in types.
- Use the narrowest visibility callers need.
- Keep `println!` and `eprintln!` out of library code. Inherit `[workspace.lints]` from the root [Cargo manifest](../../Cargo.toml), which forbids `unsafe` and rejects unfinished and debug macros. Keep those lints in force. Scope lint exceptions to the affected item or expression. Supply `reason = "…"` explaining the invariant. Prefer `#[expect(...)]` when the diagnostic applies in every checked configuration so a stale exception fails CI. Review import grouping, reasoning and API contracts manually.

## GPUI theme

- Use colors from [`theme.rs`](../../crates/oxidevault-app/src/theme.rs) in views. Add each new color pair to the contrast test and use the rust/copper accent defined in the [blueprint](../specs/00-blueprint/blueprint.md).
