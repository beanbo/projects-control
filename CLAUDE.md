# Projects control

Windows 11 tray/desktop "control panel" for the owner's local projects. Tauri 2 (Rust core) + React 18/TS/Vite/zustand.
The app knows no project: each module comes from a `pc-module.json` manifest plus an HTTP agent on loopback that the app polls.
Docs, comments, UI strings and commit messages are in Russian.

## Commands (from `package.json` scripts, root; Rust from `src-tauri/Cargo.toml` workspace)
| What | Command | Notes |
|---|---|---|
| TS tests | `npm test` | vitest run; 27 tests (8 files), < 1 s |
| Typecheck | `npm run typecheck` | `tsc --noEmit`, ~2 s |
| Rust clippy | `cd src-tauri && cargo clippy --workspace --all-targets -- -D warnings` | zero warnings enforced in `.github/workflows/ci.yml`; `src-tauri/rustfmt.toml` |
| Rust tests | `cd src-tauri && cargo test --workspace` | pure, no OS side effects (130+ tests incl. 3 invariants); ~25 s warm |
| Integration | `npm run mock`, then `cargo test -p pc-core --features integration --test mock -- --test-threads=1` | 8 acceptance/integration tests against mock on 127.0.0.1:8180; also run in CI |
| Dev smoke | `powershell -NoProfile -ExecutionPolicy Bypass -File tools/smoke-dev.ps1` | launches release exe strictly in `PC_PROFILE=dev --autostart`, checks 0 WebView2 procs |
| UI only | `npm run dev` | Vite :1420 (strictPort). In a plain browser it renders `tests/fixtures/snapshot.json` |
| Dev app | `npm run seed:dev`, `npm run mock`, `npm run tauri:dev` | dev profile, uses `tauri.dev.conf.json`. seed writes `%APPDATA%\ProjectsControl-dev\settings.json` with the `handoff/examples` manifests; skips if it exists |
| IPC types | `npm run gen:ipc` | `tools/gen-ipc.mjs`: deletes and regenerates `src/bridge/ipc/` + `src/bridge/ipc-types.ts` from ts-rs (feature `ts-export`), then tsc. Run it after changing any exported Rust type; never hand-edit the output |
| Release | `npm run tauri:build` | release exe + NSIS setup in `src-tauri/target/release/bundle/nsis/Projects control_<v>_x64-setup.exe` |
| Install | `npm run install:local` | tests → build → stops installed app → silent NSIS `/S` → cleans `.bak-*` → launches `--autostart` |
| Publish | `npm run release:publish` | tests → build → packages `ProjectsControl-Setup-<v>-x64.exe` + `.sha256` → pushes tag + GitHub Release (`beanbo/projects-control`) |
| Token | `projects-control.exe --set-token <module_id>` | token on stdin → Credential Manager; exit 0 ok, 2 empty, 3 keyring error |

Other flags: `--autostart` (start hidden if minimize-to-tray), `--toast-activated`, `--spike <name>` / `PC_SPIKE`. Env: `PC_PROFILE=dev|release`, `PC_LOG` (EnvFilter, default `info`).
`tools/measure-*.ps1|py` are budget/loopback measurement scripts; `tools/gen-tray-icons.py` regenerates the tray icons.

## Architecture (big picture)
- `src-tauri/src/` is a thin Tauri layer. It holds:
  - the commands (`commands/`, list in `app.rs` `generate_handler!`);
  - the OS adapters in `os/`: toasts through a COM activator, AUMID and Start-menu shortcut, tray, autostart via `ITaskService`, window focus, session end;
  - `profile.rs`: Dev/Release identities.
- `src-tauri/crates/` (no Tauri dependency):
  - `pc-contract`: manifest parsing; lenient `normalize` of agent JSON, which produces lints rather than errors; `sanitize`.
  - `pc-core`: the core. It has its own tokio runtime (2 workers) and `core.rs`, the orchestrator. Each module gets one actor (`actor.rs`), the single writer of that module's state: it polls, runs the breaker and flap logic, and applies notify policy. `ViewStore` feeds `outbox.rs`, the only place that diffs sections; it produces `Batch`/`Snapshot` (≤ 1 per 100 ms) and the tray view. Also: a `store/` thread with an atomic JSON `Repository`, the IO lanes for foreign paths, and `secrets.rs` (keyring).
  - `pc-tail`: byte-based log tail with Seek. It is the only code that reads module log files; logs can be > 1 GB.
  - `pc-tickets`: the tickets feature, plugged in through the `FeatureHook` port (§3.14).
- Frontend (`src/`):
  - `bridge/core.ts` subscribes once to a `tauri::ipc::Channel` stream that carries a `seq`, and resubscribes on a gap;
  - `app/store.ts` `applyCoreMessage` applies it;
  - `bridge/commands.ts` wraps the commands;
  - `features/{modules,notifications,settings,tickets}`.
- The UI never polls. Polling cadence = max(manifest `poll_sec`, settings). Defaults: status 30 s, events 60 s, data 300 s, log 60 s. 3 failures → `suspect`, backoff ×2 up to 120 s.
- Module discovery: only `settings.json` `manifest_paths` (a file or a directory). No auto-discovery. Manifests and settings are re-read every 60 s, and on "rescan" in Settings.
- Tickets:
  - The manifest `tickets` block names `repo`, `dir`, `results_dir` and `prompts`. Tickets live in the project repo: `<dir>/<id>/ticket.json` + `local.json`, with prompt presets in `pc-prompts.json`. Mantis HTML import is `mantis.rs`.
  - GUI handoff: the prompt goes to the clipboard and the Claude Desktop window is focused or launched.
  - CLI handoff: `claude -p --permission-mode plan|acceptEdits --output-format text --max-turns 30`, with cwd = the repo. The prompt goes in on stdin, with ticket text wrapped in nonce tags. `claude` comes from `features.tickets.claude_cli`, else `where.exe claude`.
  - Both `stdout` and `stderr` are drained concurrently into an 8 KB tail (no pipe deadlock); final run status/note is persisted into `local.json`. Open tickets tab watches the tickets directory fingerprint every 10 s.
- Transports (v1.0): HTTP loopback (`127.0.0.1`/`localhost`/`[::1]`) is the only active transport (`none` for `planned: true`). File transport stubs were removed before v1.0 (ADR-32). Active jobs are recovered on startup via `GET /jobs` (C13).
- Variable edits: `edits_apply_reload` runs `reload` (fallback `restart`), `edits_apply_restart` runs `restart`, and `edits_discard` rolls back non-secrets via `PUT prev` (keeping the mark on error).

## Invariants and gotchas
- **No project knowledge in production code.** That means no module id, port, path or skill name in `src/**`, `src-tauri/src/**` or `crates/*/src/**`. `src-tauri/tests/invariants.rs` greps for the ids in `tests/fixtures/manifests/examples/`. Project data lives only in `tests/fixtures/` and `handoff/examples/`.
- Full list: architecture §5.5. Key points:
  - only `pc-contract::normalize` parses agent JSON;
  - every toast goes through `notify::policy::decide`;
  - all state files go through `Repository`;
  - tile order lives only in `src/features/modules/order.ts`;
  - no `href`/`src` in the UI may come from external data.
- Contract: `integration/CONTRACT.md` (frozen v1.0) is the source of truth; `invariants.rs::contract_lint_codes_match_docs_and_ui` enforces parity between `pc-contract`, `integration/CONTRACT.md`, and `src/features/settings/lints.ts`. Change `pc-contract`, `CONTRACT.md`, `lints.ts`, and `integration/verify-agent.mjs` together.
- NSIS installer hooks (`src-tauri/nsis/hooks.nsh`): on full uninstall (`$UpdateMode <> 1`), deletes `ProjectsControl` scheduled task, HKCU AUMID/CLSID keys, and Start-menu shortcut while preserving `%APPDATA%\ProjectsControl`.
- Ports: dev mock on 8180 (8182 was used for the 30-module budget runs), Vite on 1420/1421. Real modules use the global port registry.
- Dev and Release have fully separate OS identities and can run side by side:
  - AUMID, CLSID, shortcut, scheduler task (`ProjectsControl` vs `ProjectsControl-dev`) and dirs all differ;
  - the profile follows `debug_assertions` unless `PC_PROFILE` overrides it.
- **Every launch re-registers its profile's identity onto `current_exe()`.** That covers the HKCU AUMID and `CLSID\…\LocalServer32` keys and the Start-menu shortcut. It runs before the single-instance check, and the core also starts on that profile's state dir.
  - So never run a release-profile binary from `target\` or anywhere else outside the install dir without `PC_PROFILE=dev`. It would re-point the installed app's toasts and shortcut at that exe.
  - The Settings autostart toggle likewise rewrites the scheduler task to the *current* exe. The scheduler is the only source of truth for autostart; it is not stored in `settings.json`.
- State paths (Release; Dev adds a `-dev` suffix):

  | What | Where |
  |---|---|
  | `settings.json`, `seen-events.json`, `edits.json`, `icon.png` | `%APPDATA%\ProjectsControl\` |
  | Logs (`app.YYYY-MM-DD.log`, daily, 7 kept) | `%APPDATA%\ProjectsControl\logs\` |
  | WebView2 data | `%LOCALAPPDATA%\ProjectsControl\webview` |
  | Tokens | Windows Credential Manager |
  | Exe | `%LOCALAPPDATA%\Projects control\` (with a space) |

  Schemas are in architecture App. C.
- `schema ≠ 1` in a state file → the app backs it up and resets to defaults, with no migrations. The app picks up external edits to `settings.json` within 60 s. `seed-dev-settings.ps1 -Profile release -Force` would overwrite the real settings.
- **While the installed app is running:**
  - its exe is locked: quit from the tray before installing (the `.bak-*` files in the install dir are leftovers of manual rename-and-copy updates);
  - leave `%APPDATA%\ProjectsControl` alone and leave the `ProjectsControl` task untouched;
  - don't assume the installed exe equals HEAD: compare it with `target\release\projects-control.exe`.
- Agents are independent processes owned by their projects. The app only GETs; it POSTs an action or PUTs a var only when the operator asks. Building, testing and installing do not touch them.
- Code style:
  - doc comments cite architecture sections and ADRs, e.g. `(§3.13, ADR-23)`; keep that habit;
  - tracing events are dotted names (`startup.profile`, `module.status`);
  - user-facing text lives in `texts.rs` (in pc-contract, pc-core and the Tauri layer) and in `src/lib/texts.ts`.
- Commits: one short Russian line, often `Area: what changed` (`Ядро: …`, `Трей: …`, `Дизайн: …`). Remote: `https://github.com/beanbo/projects-control`.

## Deeper docs
- **Current architecture: `docs/architecture/architecture.md` (v4, 367 KB, very long lines).** Never read it whole: grep `^##`/`^###` and read only the section you need.
  - §3: the Rust core. Inside it, §3.2 module lifecycle, §3.10 notifications, §3.11 persistence, §3.13 profiles/tray/autostart, §3.14 tickets.
  - §5.5 invariants, §6 failure scenarios, §10 ADRs.
  - App. B: commands. App. C: state files.
- `v1.md`/`v2.md`/`v3.md` and `review-wave*`/`response-wave*` are review history only. The `.json` files are 175–470 KB; don't open them.
- `docs/acceptance.md`: test inventory and measured budgets. `docs/plan.md` and `docs/step-*-report.md`: build steps 0–6, all done.
- `docs/module-diff/`: per-module gaps between the design and the real agents.
- `integration/`: `CONTRACT.md`, `prompt-integrate-module.md`, `verify-agent.mjs`, and agent templates for Python and Node.
- `handoff/`: the original spec (`app-spec.md`), `design-tokens.md` (→ `src/styles/tokens.css`), mock data and HTML mockups. `tray/` is the tray design handoff.
