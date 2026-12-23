![Checalisto](docs/images/banner.png)

# Checalisto

Employee check-in and check-out for a small clinic or office: one shared Windows PC, a PIN per person, and every record
kept on that computer. The program and its guide are in Spanish.

> **Test release, no support.** This is an early version, tested under Wine but **not yet on real Windows**. It is free
> software provided as is, **without warranty and without support**: issues are closed and questions are not answered.
> Keep another record of working hours while you try it.

> **En español:** checador de entrada y salida para Windows 10 y 11. Descarga el instalador desde
> [Releases](https://github.com/psyrax/checalisto/releases); ahí mismo está la hoja de instrucciones en PDF.
> Es una versión de prueba, **sin garantía y sin soporte**.

| | |
|---|---|
| ![Punching](docs/images/marcar.png) | ![Reports](docs/images/reportes.png) |

*Everyone in the screenshots is made up.*

## What it does

- **Punching:** pick your name, type your PIN, tap Entrada, Descanso or Salida. Each person can see their last 15 days.
- **Administration:** people, schedules, corrections with a reason, days off, and reports in Excel or CSV.
- **Honest records:** punches cannot be deleted. A correction voids the original, links to it and says who did it.
- **Careful with failure:** hourly backups, a recovery screen for damaged data, and warnings when the PC clock is changed.
- **Local:** no accounts, no telemetry. The internet is used only to look for updates, and only if you ask.

## Limits

- The database is not encrypted, and a shared PIN cannot be told apart from its owner.
- One PC only. No PDF reports and no overtime or payroll calculation.
- The installer is not code-signed, so Windows SmartScreen shows a warning.
- It is not legal advice. Check with your accountant or lawyer what your workplace must record.

## Updates

The *Versión* page asks GitHub for a newer release, on demand or once a day if an administrator turns that on. It makes a
backup, downloads the installer and checks an Ed25519 signature covering the version and the file's SHA-256 before Windows
asks for permission. A file that does not match is discarded, and the installed version keeps working. The public key is
[`crates/update/release-key.pub`](crates/update/release-key.pub).

## Building

```bash
cargo test --workspace      # rules, failure cases, 100 kills in the middle of writes, updates against a local server
CHECALISTO_DATA_DIR=/tmp/checalisto CHECALISTO_WINDOWED=1 cargo run -p checalisto   # the interface also runs on macOS

# Windows installer, cross-compiled with MinGW and NSIS in an Apple `container`
container build -t checalisto-build -f installer/Containerfile installer    # once
./installer/build.sh                                                        # dist/Instalar-Checalisto-<version>.exe
```

| Folder | Contents |
|---|---|
| `crates/core` | Rules, SQLite storage, backups, reports. No interface |
| `crates/update` | Finding, downloading, verifying and installing releases; the `release-sign` tool |
| `crates/app` | Slint interface |
| `installer` | NSIS script, build container, artwork |

Never edit a released database schema: append to `MIGRATIONS` in `crates/core/src/store.rs`. If you fork, replace the
public key and `RELEASES` in `crates/update/src/lib.rs`, or your users will not be able to update.

## License

[GPL-3.0](LICENSE). Built with [Slint](https://slint.dev), used here under the GPL. The embedded font is
[Source Sans 3](crates/app/assets/fonts/LICENSE-SourceSans3.txt) (OFL).
