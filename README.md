# OpenRemote

Remote desktop over Tailscale, with no servers to run. Devices connect to each other directly. A Rust core makes every decision, and each platform's native app only draws what the core hands it.

- Viewers: macOS, iPhone, iPad, Windows, Linux
- Hosts: macOS, Windows, Linux
- Transport: QUIC over Tailscale addresses. Video prefers HEVC 4:4:4

Not released yet.

## Build

Tool versions are pinned with [mise](https://mise.jdx.dev).

```sh
mise install
cargo xtask check
```

| Command | What it does |
|---|---|
| `cargo xtask gen` | Regenerates code from `proto/` and `design/` |
| `cargo xtask check` | Format, lint, tests, generated files, layer rules, strings |
| `cargo xtask apple` | Builds `COpenRemote.xcframework`. The apps are in `apps/apple/OpenRemote.xcodeproj` |
| `cargo xtask windows` | Windows app and MSI |
| `cargo xtask linux` | deb, rpm, PKGBUILD |

## Layout

| Folder | Contents |
|---|---|
| `proto/` | Messages: the wire protocol, shell ↔ core, app ↔ daemon |
| `design/` | Strings (en, ko), design tokens, icon, UI state fixtures |
| `crates/` | Rust libraries: state machines, transport, media, and OS code in `platform-*` |
| `apps/` | What gets installed: the Apple, Windows and Linux apps, and the host daemon `hostd` |
| `xtask/` | Build, code generation, checks |

Rules for contributors are in [AGENTS.md](AGENTS.md).

## License

[Apache-2.0](LICENSE)
