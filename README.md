# PasteHop

Copy on your PC, paste on your phone.

Copy a caption, a message or a link, then click the small floating button or press **Ctrl + Alt + P**. The text goes straight to your Android phone's clipboard, ready to paste into anything.

No account, no cloud. The text goes directly from your PC to your phone over your own network.

This is an early version: Windows to Android, text only.

**[Download the latest version](https://github.com/googly2129/PasteHop/releases/latest)**

## Set up

1. **PC:** download and run `PasteHop-Setup.exe`. The app is not signed, so Windows may say "unknown publisher". Click **More info**, then **Run anyway**. If Windows asks about network access, choose **Allow**.
2. **Phone:** download `PasteHop.apk` on your Android phone (Android 8 or newer) and open it. Android will ask you to allow installing from that app.
3. Tap **Scan code** on the phone and point it at the code on your PC.

That is it. The phone reconnects by itself from then on.

Both devices need to be on the same router. The phone uses its Wi-Fi, and the PC can use Wi-Fi or a cable. Guest Wi-Fi usually will not work, because it keeps devices apart.

If Windows blocks the connection, the PasteHop window shows an **Allow phones on my network** button. It only lets in devices on your local network.

**No shared network?** Turn on your phone's hotspot and connect the PC to it. This also helps on university, office and cafe networks, which often stop devices from seeing each other.

## Using it

- Click the button, or press the shortcut, to send what you last copied.
- Drag the button anywhere. Right-click it for settings, where you can change the shortcut or hide the button.
- If your phone is out of reach, the PC holds the text for two minutes and delivers it when the phone comes back.

Android keeps a small notification while the app is listening. If your phone stops receiving after a while, open the app and tap **Keep running in the background**.

## Privacy

- Nothing is sent until you click the button or press the shortcut. Copying alone sends nothing.
- The connection is encrypted, and your phone only talks to the exact PC it scanned.
- Text is never saved to disk by either app. The phone shows the last text until the app closes.

The details, including what this does not protect against, are in [docs/PROTOCOL.md](docs/PROTOCOL.md).

## Build it yourself

**PC app:** needs [Node.js](https://nodejs.org) and the [Tauri requirements](https://tauri.app/start/prerequisites/).

```
cd desktop
npm install
npm run tauri dev      # run it
npm run release        # make the installer
```

**Android app:** needs JDK 21 and the Android SDK.

```
cd android
./gradlew assembleDebug
```

**Tests:** `cargo test --lib` in `desktop/src-tauri`, and `./gradlew testDebugUnitTest` in `android`.

## Next

- Phone to PC
- A browser page for iPhones and friends, with nothing to install
- Links, images and small files
- Mac and Linux

## License

[MIT](LICENSE)
