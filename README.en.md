# ChasePaw · Windows v1.4.1

[中文 / Chinese README](README.md)

ChasePaw (formerly CatCursor Rust) is an independent lightweight native Windows desktop pet, written in Rust + Win32 + Direct2D. It supports 15 live-generated animals, with no Electron, WebView2 or prerecorded animation-frame dependency.

> **Repository transition:** v1.3.0 supports both the original `snowmanwa/CatCursor-Windows-rust` and the current `snowmanwa/ChasePaw` address, verified against one immutable GitHub repository ID. v1.4.1 is the current stable release; earlier clients may need a manual official download. [Migration and compatibility notes](docs/REPOSITORY-MIGRATION-v1.3.md#english)

## Motion gallery · Native rendering

| Laser chase | Yarn-ball interaction |
|:---:|:---:|
| ![Cat chasing a laser](docs/gifs/laser-chase.gif) | ![Cat pushing a yarn ball](docs/gifs/yarn-ball.gif) |
| **Grooming** · 5.9 s | **Tail chase** · 3 s |
| ![Cat grooming its paw](docs/gifs/groom.gif) | ![Cat chasing its tail](docs/gifs/tail-chase.gif) |

The first two clips come from actual native Windows rendering with controlled input; the last two are native motion previews (tail chase retimed to three seconds). All showcase ChasePaw's own live-generated motion. Optional life actions are available for the black and orange cats only and are off by default.

## What's new in v1.4.1

- Native system Mica on eligible Windows 11 settings windows, with an opaque native fallback otherwise. All four tabs, light/dark themes and one-click cursor recovery remain. Time-based smooth scrolling preserves high-resolution wheel remainder and reversal distance, and stabilizes a control under a held click.
- Persistent disk frame caching by effective animal identity, size, renderer and architecture; no automatic eviction of valid disk caches. Previous in-memory animal resources are released on selection changes; older cache formats without trustworthy identity are retained but may require an initial rebuild.
- Full cold baking runs in a short-lived separate process. Performance settings show recognized cache count and logical size; explicit cleanup stops writers, switches to live rendering and stays in live mode until caching is manually enabled again.
- Same-runner hosted Windows tests cover native scrolling, cache reuse, cold-bake cancellation and cleanup. In the full-bake-ready comparison, main-process private-memory reading at 60 seconds after closing settings was 11.24→11.37 MiB (immediate→smooth); active scrolling incurs additional CPU. See the [validation scope](docs/RELEASE-v1.4.1.md#english), not a guarantee for physical devices.

## What's new in v1.4.0

- Retains the original native animals, four-page settings, full-bake mode and cursor recovery. Adds opt-in exact on-demand disk caching, move-only DIB presentation optimization, adaptive pacing and performance-page metrics.
- Native asset initialization and multi-monitor movement optimizations; opt-in advanced text/candidate avoidance, contextual dragging, Ctrl+Alt+P pause hotkey, capture exclusion, elastic cat wand and black-cat gait-contact pawprints. New options are off by default. Capture exclusion depends on supported Windows APIs and reports failure instead of claiming universal protection.
- For black and orange cats only, enable **Settings → Interaction → Original life actions (black/orange cats experiment)** (off by default). A nearby still pointer can prompt grooming (5.9 s) or a tail chase (3 s). Move the pointer away after a pause for a short pounce (1.3 s), or linger near an unshared outer display edge for a wall stretch (2.8 s). The pet returns to ordinary following if clearance or input interrupts the action. The other 13 pets retain their existing motion.

## Downloads (v1.4.1)

| Download | Windows x64 | Windows ARM64 (native) |
|---|---|---|
| Standalone EXE | [EXE](https://github.com/snowmanwa/ChasePaw/releases/download/v1.4.1/ChasePaw-v1.4.1-Windows-x64.exe) | [EXE](https://github.com/snowmanwa/ChasePaw/releases/download/v1.4.1/ChasePaw-v1.4.1-Windows-arm64.exe) |
| Portable ZIP | [ZIP](https://github.com/snowmanwa/ChasePaw/releases/download/v1.4.1/ChasePaw-v1.4.1-Windows-x64.zip) | [ZIP](https://github.com/snowmanwa/ChasePaw/releases/download/v1.4.1/ChasePaw-v1.4.1-Windows-arm64.zip) |
| Per-user Setup | [Setup.exe](https://github.com/snowmanwa/ChasePaw/releases/download/v1.4.1/ChasePaw-v1.4.1-Windows-x64-Setup.exe) | [Setup.exe](https://github.com/snowmanwa/ChasePaw/releases/download/v1.4.1/ChasePaw-v1.4.1-Windows-arm64-Setup.exe) |

[Release](https://github.com/snowmanwa/ChasePaw/releases/tag/v1.4.1) · [Release and validation notes](docs/RELEASE-v1.4.1.md#english) · [SHA-256 checksums](https://github.com/snowmanwa/ChasePaw/releases/download/v1.4.1/SHA256SUMS.txt) · [Build manifest](https://github.com/snowmanwa/ChasePaw/releases/download/v1.4.1/build-manifest.json)

## Previous v1.3 improvements

- Native four-tab settings: Appearance, Pointer, Interaction, and Performance. Introduced glass styling (replaced by Mica in v1.4.1), independent page scrolling, light/dark themes, live controls, and staged preferences.
- Real previews of all 15 animals and 17 original cursor roles. Cursor preview sizes of 32/48/64 DIP are local previews only; they do not change Windows pointer size. The optional cursor theme remains off by default and includes one-click system-pointer recovery.
- Pet-preview rendering uses an isolated short-lived process instead of retaining native preview resources in the pet after settings close. A same-machine baked-cache comparison reduced closed-settings private memory (app plus guard) from **27.97 to 21.00 MiB (−24.9%)**.
- Fixes a brief pause on releasing a ball-drag with the cat-themed system cursors active. Ordinary drag transitions no longer repeatedly uninstall and reinstall the entire cursor theme; safety recovery remains intact.
- Supports both approved repository addresses and preserves SHA-256, architecture checks, legacy executable aliases and update safeguards. The public source tree is leaner; existing validation evidence remains available in its pinned historical snapshot.

These are hosted native Windows observations, not performance guarantees across hardware or physical Windows 11. See the [release notes](docs/RELEASE-v1.4.1.md#english) for measured scope and limitations.

## Pets

![Fifteen native rendered animals](docs/v09-15-native-pets.png)

Black Cat, Orange Cat, Calico Cat, Golden Shaded Cat, Panda Cat, Maodie, Brown Dog, Pug, Dachshund, Golden Retriever, Golden Hamster, Gray Rabbit, Silver Shaded Cat, Devon Rex Calico and Blue-Gray British Longhair.

## Compatibility

- Native x64 and ARM64 packages. Legacy `CatCursor-Rust` executable aliases are byte-identical to the corresponding ChasePaw executables. Emulated x64 installations do not automatically switch architecture.
- An older Setup installation upgraded by EXE only must be upgraded using the new Setup before enabling the theme, or use a standalone copy in its own directory. Uninstall stops rather than deleting the program if pointer recovery fails.
- Exit and disable startup before rolling back. The per-user installer preserves preferences and caches on uninstall. Executables are unsigned; check official SHA-256 checksums.

## Build

Windows + Visual Studio MSVC Build Tools + Windows SDK + Rust:

```powershell
.\build-windows.ps1 -TargetArch x64
.\build-windows.ps1 -TargetArch arm64
```

[Installer documentation](installer/README.md) · [Release contract](docs/RELEASING.md). Historical standalone QA remains in Git history, not in the current public source tree. Inline Rust safety-test code is excluded from release executables.

## License and attribution

Original cat character and animation engine by [@bitan_builds](https://x.com/bitan_builds). Support the original [official CatCursor site](https://www.catcursor.space/). ChasePaw is an independent community Rust port, not an official CatCursor release.

[MIT](LICENSE). Thanks to [libook/CatCursor-Windows](https://github.com/libook/CatCursor-Windows), [ICLiuLi/Meowse](https://github.com/ICLiuLi/Meowse) (formerly CatCursor4Win), [SpaceX-Vision/CatCursor](https://github.com/SpaceX-Vision/CatCursor) and community contributors. See [NOTICE](NOTICE.md).

v1.4 design references: [ICLiuLi/Meowse](https://github.com/ICLiuLi/Meowse) and [Nemo-TuTu/CatCursor-Native](https://github.com/Nemo-TuTu/CatCursor-Native), both MIT. See [NOTICE](NOTICE.md).
