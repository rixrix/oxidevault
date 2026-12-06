# Rust and GPUI

## Crate boundaries

- Keep `oxidevault-core` independent of GPUI. Keep the `keepass` crate out of `oxidevault-app` and route all app vault access through `VaultService`.
- Before changing a core or service interface, read its callers and tests. Use the existing service or GPUI patterns for the affected flow.
- Pin `gpui-pre`, `gpui-pre-platform`, and `gpui-component` to exact versions. Before adding a dependency, record why it is needed, verify its permissive license, and get the maintainer's agreement.

## Rust conventions

- Group imports in order with blank lines between groups: `std`, external crates, then `crate::` and `super::`. Let rustfmt sort each group. Use explicit imports. Glob exceptions are `use super::*` in test modules and the crate-root re-export.
- Return `Result` with the crate's `thiserror` types. In non-test code, use `unwrap()`, `expect()`, or `panic!` only where nearby code proves the invariant and a comment explains why it holds.
- Borrow inputs by default and take ownership when the function retains the value. Use enums or newtypes such as `EntryId` to enforce invariants in types.
- Use the narrowest visibility callers need. Document public modules and items, and explain non-obvious constraints in comments.
- Keep `println!` and `eprintln!` out of library code. Inherit `[workspace.lints]` from the root [Cargo manifest](../../Cargo.toml), which forbids `unsafe` and rejects unfinished and debug macros. Keep those lints in force. Scope each `#[allow(...)]` to the affected item or expression and give a one-line reason there.

## GPUI theme

- Use colors from [`theme.rs`](../../crates/oxidevault-app/src/theme.rs) in views. Add each new color pair to the contrast test and use the rust/copper accent defined in the [blueprint](../specs/00-blueprint/blueprint.md).
