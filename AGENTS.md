# OpenRemote

Remote desktop over Tailscale, with no servers to run. The Rust core decides; native apps only draw. English is the project language; user-facing strings are localized in `design/strings`.

## Where to change what

| Change | Where |
|---|---|
| Message fields | `proto/` |
| Wording, colors, spacing | `design/` |
| Decisions: state, retries, error classification, key mapping | The shared crates in `crates/`. No branching in shells |
| OS calls | `crates/platform-*` |
| Screens | `apps/<app>` |
| Anything under `generated/` | Never edit it. Change the source and run `cargo xtask gen`; don't run generators directly |

## Code rules

- **No comments in code.** Not in Rust, Swift or C#, and no `// SAFETY:` either. Names and small functions carry the meaning. The only comments are in `proto/`, where they document the messages.
- **`unsafe` lives only in `crates/platform-*` and `crates/ffi`,** each use inside one small function named for what it does. Every other crate's `lib.rs` starts with `#![forbid(unsafe_code)]`. `cargo xtask check-layers` checks both.
- **Lints are set once, in the workspace `Cargo.toml`.** `clippy::pedantic` is on and warnings are errors. `missing_safety_doc` and `undocumented_unsafe_blocks` are off because of the no-comments rule.
- **Test names read as sentences** that state what is true, like `a_rebuilt_last_fragment_keeps_its_zero_padding`.
- **Decisions are I/O-free state machines, and drivers don't branch.** State machines take the current time as an argument; sockets and timers belong to the driver around them.

## Before you finish

- `cargo xtask check` passes.
