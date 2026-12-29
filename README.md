<p align="center">
  <img src="assets/rustify_logo.png" width="72" alt="">
</p>
<h1 align="center">Rustify Lyrics</h1>
<p align="center">Follow Spotify lyrics word by word in a floating window that lets clicks through.</p>
<p align="center">
  <a href="https://github.com/razlua/rustify/releases/latest/download/Rustify-Lyrics-Windows-x64.zip"><strong>Download for Windows x64 ↓</strong></a>
  &nbsp; · &nbsp; <a href="https://github.com/razlua/rustify/releases/latest">Release notes</a>
  &nbsp; · &nbsp; <a href="#building-from-source">Build from source</a>
  &nbsp; · &nbsp; <a href="README_RU.md">Русский</a>
</p>

![A glass panel showing the current lyric lighting up one word at a time, with the previous and next lines dimmed](docs/screenshots/overlay.gif)

This Windows fork of [Rustify](https://github.com/Davidonchik/rustify) keeps lyrics visible while you work or play. The panel picks up colors from the album cover and your theme. Minimize the player and the words keep moving. Click through the panel to use the window beneath it.

## Get started

1. Download the [portable ZIP](https://github.com/razlua/rustify/releases/latest/download/Rustify-Lyrics-Windows-x64.zip) and extract it anywhere on your PC.
2. If Rustify is already running, quit it from the system tray. Launch **Rustify-Lyrics.exe** from the extracted folder.
3. Play a song and open **Lyrics**. Click the **↗** beside the lyrics provider at the bottom right. Click it again to close the overlay.

**Updating from Rustify?** This build shares your existing profile. The in-app updater still points to the original project and can replace the overlay. Get new overlay builds from [this fork’s releases](https://github.com/razlua/rustify/releases).

<details>
<summary>Verify the download with SHA-256</summary>

This community build is unsigned. Download [SHA256SUMS.txt](https://github.com/razlua/rustify/releases/latest/download/SHA256SUMS.txt) into the same folder as the ZIP. Open PowerShell in that folder and run the following before extracting.

```powershell
$expected = (Get-Content .\SHA256SUMS.txt -First 1).Split(' ')[0]
$actual = (Get-FileHash .\Rustify-Lyrics-Windows-x64.zip -Algorithm SHA256).Hash
$actual -eq $expected
```

`True` means the archive matches the published checksum. If you see `False`, discard the file.

</details>

## Move it, then let clicks through

Hold **Ctrl + Alt** to interact with the overlay. Release both keys to let clicks through again.

| While holding Ctrl + Alt | What happens |
| --- | --- |
| Drag the middle | Move the panel, including to a second monitor |
| Drag an edge or corner | Resize the panel |
| Scroll the wheel | Read lyrics that have no timestamps |
| Click **×** | Close the overlay |

Prefer the mouse? Click the **sliders** button beside the pop-out arrow, make your adjustments, then click the **lock**. Rustify remembers the position and size when you quit normally.

## Choose a highlight style

In **Settings**, search for **Highlight** under Lyrics. Changes apply to the player and the overlay.

| Mode | How the lyrics appear |
| --- | --- |
| **By word** | Each word brightens as it’s sung. Upcoming words stay dim. |
| **Fill** | Light moves across the letters as the song plays. |
| **By line** | The entire current line lights up together. |

Word timing is estimated when a song only has line timestamps. **Reduced motion** switches to whole lines. If the arrow is missing, check that the track has lyrics and that you opened the fork’s executable.

## Building from source

Use stable Rust with the MSVC toolchain, Visual Studio Build Tools with **Desktop development with C++**, and the Windows SDK. Open Developer PowerShell and run these commands.

```powershell
git clone https://github.com/razlua/rustify.git
cd rustify
cargo build --locked --release -p rustify --bin Rustify
.\target\release\Rustify.exe
```

The overlay uses Windows APIs. See the [original player guide](https://github.com/Davidonchik/rustify/blob/baf7bda849a58c1f6532d505a865a6d4c6465f72/README.md) for the full player feature list. For the original desktop client on other platforms, see the [Linux](LINUX.md) and [macOS](MACOS.md) guides.

[Contributing](CONTRIBUTING.md) · [Report an overlay bug](https://github.com/razlua/rustify/issues/new) · [Windows build workflow](.github/workflows/overlay.yml)

## Data and privacy

Rustify stores its Windows profile in `%LOCALAPPDATA%\rustify`. The overlay uses the player’s lyrics and cached artwork. It does not capture your screen. Spotify Connect is on by default and shares playback activity with Spotify. You can turn it off under **Settings → Playback**.

Keep session files, tokens, account details and private listening history out of bug reports.

## Credits and licensing

Based on [Davidonchik’s Rustify](https://github.com/Davidonchik/rustify), an independent client unaffiliated with Spotify AB. The project code is [MIT licensed](LICENSE). The bundled [playback resources](crates/rustify-core/src/playplay/data/NOTICE.md) and [reading dictionaries](crates/rustify-core/src/readings/data/NOTICE.md) have separate terms.
