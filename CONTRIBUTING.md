# Contributing

Use stable Rust and the libraries listed in
[Building from source](README.md#building-from-source).

```sh
cargo test --locked --workspace
```

The standard tests run without a Spotify account or sound card. Tests marked
`#[ignore]` may require a GPU, network access or files described in the test.
The **Test** workflow runs the standard suite on Linux, Windows and macOS.

| Path | Contents |
| --- | --- |
| `crates/rustify` | Desktop app |
| `crates/rustify/src/lyrics_window.rs` | Window placement, click-through controls and playback position |
| `crates/rustify/src/lyrics_window/paint.rs` | Glass surface, line layout and word highlighting |
| `crates/rustify/src/sung.rs` | Word and syllable timing shared with the main player |
| `crates/rustify-cli` | Command-line client |
| `crates/rustify-player` | Queue, playback, and track loading |
| `crates/rustify-audio` | Decoding, output, and effects |
| `crates/rustify-core` | Sign-in, Spotify requests, and the audio cache |
| `crates/rustify-proto` | Spotify message definitions |
| `vendor/rust-glass` | UI library |
| `themes` | Color themes of the gallery and the guides for themes, see its [README](themes/README.md) |

Please add a test for a bug you fix, and keep tokens, account names, and device
IDs out of issues and logs. New text in the app needs a translation in every
file of `crates/rustify/src/i18n`. If your own language is missing, copy a pair
of these files and add it in `i18n/mod.rs`.

On Linux, `scripts/ui-lab.sh walk` clicks through the interface on made-up data
and saves pictures of it, and `scripts/ui-lab.sh run` opens it in a window.

## Testing the overlay

On a Windows desktop, run the focused tests from the repository root. The window test briefly opens a panel and checks which window receives input.

```powershell
cargo test --locked -p rustify --bin Rustify -- lyrics_window --test-threads=1
```

For changes to timing or input, also try these steps in the app.

- Switch between By word, By line and Fill while the panel is open. Pause, seek backwards, then resume.
- Minimize the player and change tracks. Check that the previous song’s text disappears.
- Click a control underneath the panel. Hold Ctrl + Alt, adjust the size and position, then release the keys and try again.
- Quit normally and reopen the panel. If you have two displays, test a different display scale.

## Packaging a Windows build

Run `cargo build --locked --release -p rustify --bin Rustify` followed by `./scripts/package-overlay.ps1`. The portable ZIP and its checksum are written to `dist/overlay`. The [manual Windows workflow](.github/workflows/overlay.yml) runs the same steps on a GitHub-hosted runner.

Never include a local profile, logs, credentials or a debugging database in a release. Use the overlay packaging script to include the license and third-party notices.
