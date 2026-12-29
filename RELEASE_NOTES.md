# Rustify Lyrics for Windows x64

Keep lyrics above other windows while your mouse clicks pass through to the app underneath. The glass panel picks up colors from the cover art and remembers its size and position.

## Start listening

1. Download **Rustify-Lyrics-Windows-x64.zip** and extract it. The source archives are for developers.
2. Quit any running copy of Rustify from its tray menu. Open **Rustify-Lyrics.exe** in the extracted folder.
3. Play a song, open **Lyrics**, then click the **↗** beside the lyrics provider.

Hold **Ctrl + Alt** to move the panel, drag an edge to resize it, or use the wheel to read untimed lyrics. Release the keys to let clicks through again. The sliders and lock buttons offer the same controls without a keyboard.

## Highlighting

Choose **By word**, **Fill** or **By line** in the lyrics settings. The overlay follows your timing offset and seeks. Rustify estimates word timing on songs with line timestamps only. Reduced motion uses whole lines.

## Before updating

This unsigned community build shares your Rustify profile. The in-app updater still points to the original project. Use [this fork’s releases](https://github.com/razlua/rustify/releases) to keep the overlay.

Check the ZIP with `Get-FileHash .\Rustify-Lyrics-Windows-x64.zip -Algorithm SHA256` in PowerShell and compare the result with **SHA256SUMS.txt** before extracting.

Based on [Rustify](https://github.com/Davidonchik/rustify) 0.2.2. The overlay is available on Windows only.
