# HyperX Gaming Launcher

A Linux desktop game launcher built in Rust with [GPUI](https://www.gpui.rs/). It manages game installations, compatibility runners (Wine / Proton), download queues, and per-game launch settings through a layered GPU-accelerated interface.

> **Status:** Native Linux Proton backend (`hyperx-backend-linux`) is integrated and acts as the default production backend. The in-memory mock backend (`hyperx-backend-mock`) remains available for UI rapid prototyping via `--features dev-mock` and `./dev.sh`.

## Architecture

The workspace is split into seven crates with strict boundaries between domain models, backend traits, Linux subsystem implementations, UI primitives, and application wiring:

| Crate | Path | Responsibility |
| --- | --- | --- |
| `hyperx-domain` | `shared/domain` | Shared types for library entries, installs, download queues, runners, repositories, settings, and button state machine |
| `hyperx-backend-api` | `backend/api` | Async `LauncherBackend` trait and `BackendEvent` stream contract |
| `hyperx-backend-linux` | `backend/linux` | Native Linux backend: Proton catalog, runner downloader/tar unpacker, prefix manager, UMU-launcher bridge, atomic persistence |
| `hyperx-backend-mock` | `backend/mock` | In-memory mock backend with five scenario presets and simulated download/launch ticks |
| `hyperx-ui-kit` | `frontend/ui_kit` | Single-source `DesignTokens` (`RootPalette`, colors, scales, radii, typography, motion, opacity) and reusable primitives |
| `hyperx-ui-shell` | `frontend/ui_shell` | Layered GPUI views, Dynamic Island hub, modals, asset/image caches, and reactive store bindings |
| `hyperx-launcher` | `frontend/app` | Binary entrypoint, CLI parser, embedded font registration, and store hydration |

## Current Capabilities

- **Sidebar & Available Games Drawer:** Reorderable game rail, context menu actions, and an animated catalog drawer showing dynamic game sizes in GB (download size before install, installed size once installed).
- **Home Stage:** Per-game hero background with fade transitions, version/update/runner/size metadata pills, live download progress telemetry, and launch/update/pause/resume controls.
- **Dynamic Island:** Morphing top pill displaying the active profile avatar, 12-hour clock, live game/runner progress rings, and expandable panels for Downloads, Runners, Settings, Profile, and Notification History.
- **Modals:** Tabbed Game Settings (General, Launch, XXMI Mods, FPS Unlock, Compatibility, Manage, Uninstall), Download & Import Game configuration, and Repository Manager.
- **Design System:** All colors, spacing, radii, typography, durations, and hover/animation opacities live in `DesignTokens` (`frontend/ui_kit/src/tokens.rs`), enforced by a static token audit test.

## Requirements

- Rust toolchain supporting Edition 2024
- Linux with Wayland or X11 development libraries required by GPUI

## Running Locally

Run the launcher with the real Linux backend:

```bash
cargo run -p hyperx-launcher
# or using dev script:
./dev.sh --real
```

Run in mock UI development mode:

```bash
cargo run -p hyperx-launcher --features dev-mock -- --mock-preset populated
# or using dev script:
./dev.sh
./dev.sh --mock-preset downloading
./dev.sh watch --mock-preset populated
```

### CLI Options

```text
hyperx-launcher [OPTIONS]

OPTIONS:
    --real                  Use native Linux backend (default)
    --install <ID>          Focus an installation card on startup
    --mock-preset <NAME>    Select initial mock scenario preset (requires dev-mock feature):
                            populated | empty | downloading | runner | limited
    -h, --help              Print help message and exit
```

## Testing & Verification

Run Clippy and the full workspace test suite:

```bash
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

The test suite covers the domain state machine, mock backend scenarios, GPUI headless rendering and layout bounds, Dynamic Island morphing/toast behavior, and the static design-token audit.

## License

MIT
