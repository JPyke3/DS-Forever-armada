# Android Settings artwork

DS Forever for Android 1.0.46, build 1575, drew these PNGs at twice the size of the original picture wells. The exporter invokes the APK's original Canvas renderers with the default preview state. Game-derived textures and character data are absent from these exports. The app's own drawings fill the wells.

The Edit Home and Reset Home frames have identical pixels in the default state and share one PNG. Armada also uses the Android Memory frame for Video memory cap, which Android groups under Memory.

The upstream artwork is distributed under GPL-3.0. See the [DS Forever source at 91c027c](https://github.com/Jreese702/DS-Forever/tree/91c027c060e8e23276e984baf8b90d6b9f2d8442).

To reproduce the exports, connect an Android device with that release installed. Use JDK 17, Android SDK Platform 36, and Build Tools 35.0.0. Set `ANDROID_HOME` to the SDK path and run this command from the repository root.

```bash
armada/tools/render-android-settings-art /path/to/output
```
