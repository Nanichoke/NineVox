# NineVox 0.6.1

**English** · [Tiếng Việt](README.vi.md)

Real-time noise reduction and voice shaping for your microphone on Windows. Everything runs on your PC; your audio and
settings are never sent anywhere. NineVox goes online only to [look for a new version](#updates).

```text
Real microphone -> NineVox -> CABLE Input  ~~(VB-CABLE)~~>  CABLE Output -> Discord / OBS / meeting app
```

![The NineVox main screen](docs/desk-en.png)

**[Download the latest version](https://github.com/Nanichoke/NineVox/releases/latest)** · Windows 11 64-bit · free and open source under the [MIT License](LICENSE)

- RNNoise noise reduction, rumble filter, gate, 10-band EQ, compressor, and limiter.
- DSP voice changer with deep and female voices. The AI female voice is experimental and comes with **no engine or model**; you download and set those
  up yourself.
- Live listening, A/B comparison, profiles, global hotkeys, tray icon, and English and Vietnamese interfaces.

This page covers setup and daily use. The [Vietnamese README](README.vi.md) has the full details.

New in 0.6.0: the main screen is a [studio desk](#the-studio-desk). Only the interface changed. The sound, latency, profiles, voice library,
settings, and all four color combinations are the same as in 0.5.1.

New in 0.6.1: you can [adjust three things right on the desk](#adjust-things-on-the-desk). Press the round button on the microphone to turn the
voice changer on or off, drag the ring to set RNNoise, and drag the faders to change the EQ. **Color**
in Settings now offers NineVox, Green, and Blue. **Start/Stop** is now on the desk's monitor, **Profile** is at the bottom left, and
**Diagnostics** is at the bottom right. Settings can [check for updates](#updates). The sound processing is unchanged.

## 1. Install VB-CABLE

NineVox needs a virtual audio cable to pass your voice to other apps, and does not install one for you.

1. Download VB-CABLE from <https://vb-audio.com/Cable/>.
2. Extract the ZIP file, then run the setup program as administrator.
3. Restart your PC.

## 2. Start NineVox

1. Download `NineVox-…-windows-x64.zip` from the [releases page](https://github.com/Nanichoke/NineVox/releases/latest).
2. Extract it to a folder of its own that you can write to, such as `D:\NineVox`. Avoid `Program Files`, because NineVox keeps its settings next to
   the exe.
3. Open `ninevox.exe`.

The exe is not code-signed, so Windows SmartScreen may warn you the first time. Download only from the releases page above. To check the file, compare the
output of `Get-FileHash NineVox-0.6.1-windows-x64.zip` with the `.sha256` file next to it.

To build from source instead, install [Rust](https://rustup.rs/) 1.95 or later with MSVC. Exit any copy that is already running (right-click the tray
icon and choose **Exit**), then:

```powershell
cd "<NineVox folder>"
cargo run --release
```

After building, the program is at `target\release\ninevox.exe`.

| Option | What it does |
|---|---|
| `--tray` | Starts in the tray without showing the window |
| `--opaque` | Uses a solid window without the Windows glass effect. Try it if the window looks wrong |

To change the language, open **Settings** (**Cài đặt** in Vietnamese) and pick **English** in the first row. A new
installation follows Windows: Vietnamese if Windows is in Vietnamese, English otherwise.

## 3. Choose your devices

1. Open **Devices**.
2. Under **Real microphone**, select your physical microphone.
3. Under **Output (CABLE Input)**, select **CABLE Input** or **CABLE In 16 Ch**.
4. Press **Back to desk**, then press **Start** at the bottom of the monitor.
5. Click anywhere else on the monitor to open **Overview**. Speak normally and adjust **Input gain** until input peaks fall between -20 and -6 dB.

## 4. Set up Discord or OBS

**NineVox plays into CABLE Input. Your other apps listen to CABLE Output.**

- **Discord**: open User Settings > Voice & Video and set the input device to **CABLE Output**. Turn off Discord's own
  noise suppression (Krisp), because two noise reducers in a row can distort your voice.
- **OBS**: add an Audio Input Capture source and select **CABLE Output**.
- **Meeting apps**: select **CABLE Output** as the microphone.

Keep NineVox running while you talk. If you close the window, choose **Hide to tray** to keep the audio going; if you
exit, the microphone goes silent in those apps.

## The studio desk

NineVox opens on the desk. Each item shows its real state. Click an item's label, the one with **›**, to open its page.

| Item | What it shows | Label opens |
|---|---|---|
| **Monitor**, at the back | Running or stopped, input and output levels, the path Mic → Noise → Voice → EQ → CABLE Output, latency, DSP load, alerts | **Overview** |
| **Microphone**, on the left | The voice you picked and its state | **Voice changer** and the voice library |
| **Mixer**, in the middle | The preset, the level of each band, and a faint line for your overall EQ curve | **EQ** |
| **Panel** to the right of the mixer | RNNoise amount, gate, and rumble reduction | **Noise reduction** |

### Adjust things on the desk

- **The round button on the microphone** turns the voice changer on or off at once, with the voice, engine, and model you already picked. The
  button is filled only while that voice is really being sent. While it is waiting, loading, or has a problem, only its outline is colored. If you
  turn on the AI voice and the engine or model is missing, the desk tells you why and what listeners get instead. To pick a voice or fix a
  problem, click the **Voice changer** card below the microphone.
- **Drag around the ring** on the noise panel to set RNNoise from 0 to 100 %. Gate and rumble reduction stay as they are. If RNNoise is off, the
  ring is locked; turn RNNoise on from the **Noise reduction** page.
- **Drag a fader** up or down to change an EQ band by up to ±18 dB, the same range as the EQ page. **Double-click** sets only that band to 0 dB.

| Fine adjustment | RNNoise ring | EQ fader |
|---|---|---|
| Mouse wheel while hovering | 2 % per notch | 0.5 dB per notch |
| Arrow keys, after you click it or Tab to it | 1 % | 0.1 dB (up, down); left and right move to the next fader |

Each fader is a real PEQ band, so the desk and the EQ page always show the same number. The label under a fader is an approximate frequency;
hover over the fader to see which band it changes. With the default PEQ:

| Fader | 63 | 125 | 250 | 500 | 1k | 2k | 4k | 8k | 16k |
|---|---|---|---|---|---|---|---|---|---|
| Band | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 9 | 10 |
| Frequency (Hz) | 80 | 160 | 320 | 640 | 1250 | 2500 | 4000 | 9000 | 12000 |

- Band 8 (6300 Hz) can be changed only on the EQ page. Its effect still shows in the faint line.
- If you drag a fader while a simple preset is in use, the preset switches to **Custom**, starting from the sound you have now. This replaces your
  earlier Custom bands, as editing the PEQ does; undo brings them back.
- The simple presets have no band near 125 Hz or 1 kHz. Dragging either of those faders puts an unused PEQ band at that frequency.

Changes made on the desk are saved automatically, mark the profile with `*`, and can be undone. One drag, or one quick run of wheel steps, is one
undo step.

### Start and Stop

The button is at the bottom of the monitor, below the signal path. It reads **Start** in the accent color while
NineVox is stopped, and **Stop** while it is running. It only starts or stops the audio; it does not open Overview. It is dimmed until you
have picked both a microphone and an output.

Other pages cover the monitor, so there the button is at the right end of the **Back to desk** row.

### Keys at the front edge

These keys stay in the same place on every page:

- **Listen** is at the top, in the center. The text on its left says whether listening is off, or whether you hear A or B. If you listen while muted, the
  right side says **Discord is muted, only you hear this**.
- **Mute** is the largest key, just below Listen. While your mic is muted, it changes color and reads **Muted**.
- **A · Original** and **B · Processed** are directly to the left of Mute. The lit one is what you are sending.
- **Profile** is in the left corner and shows the current profile. Click it to pick another one or to open **Manage profiles…**. A `*`
  means you have changes that are not saved to the profile.
- **Diagnostics** is in the right corner and opens the audio measurements.

Pages open in the same window. **Back to desk** at the top left takes you back, and the buttons in the same row jump straight to the other
desk items. **Devices**, **Profiles**, **Settings**, undo, and the latency are always in the top row. In a narrow window the page
buttons show only icons; hover over one to see its name.

- **The microphone says "running" only while that voice is really being sent.** If the AI voice is loading, missing files, stopped by an error,
  or replaced by the fallback, it says so. On A it says **sending your voice (A)**.
- The monitor shows no measurements until audio is running.
- The desk works from the keyboard: press Tab to move between items, Enter or Space to press one, and the arrow keys to adjust the ring and faders.

## 5. Listen to yourself

Hear exactly what NineVox sends, through your headphones, while you adjust EQ and noise reduction.

1. **Put on headphones first.** With speakers, the microphone picks up the sound again and can echo or howl.
2. On **Overview**, find **Listen live** and choose your headphones. You can also choose them in **Devices**.
3. Press **Listen** there or at the front edge of the desk. If audio is stopped, NineVox starts it for you.
4. Begin with a low **Listening volume** and raise it slowly. The default is -12 dB; the range is -40 to +12 dB. The small mark
   on the slider is 0 dB, the level being sent.
5. Change EQ, noise reduction, the voice changer, or A/B and hear the difference at once. The **Listen** key at
   the front edge is on every page.

- **Mute does not stop listening.** Mute silences only what Discord or OBS receives, so you still hear yourself. To stop
  hearing yourself, turn listening off.
- You hear the sound after A/B, Output gain, and the limiter. Listening volume does not change the level you send.
- **Above 0 dB is extra boost, in your headphones only.** What Discord, OBS, and recordings get stays the same. Listening has its
  own limiter, which keeps peaks under the **Limiter** ceiling (-1 dBFS by default) so loud sound does not break up. If your
  voice is already loud, the limiter holds it back and the boost sounds smaller than the number on the slider.
- **Raise it slowly, with headphones on.** At +12 dB a knock or a shout can be very loud. With speakers, every extra dB makes
  howling more likely; the limiter does not prevent it.
- If listening is quieter than Discord's mic test, NineVox is not necessarily sending the wrong level: Discord may be raising
  your microphone volume by itself. Check the output peak on **Overview** for the level you send.
- Listening is always off when NineVox opens. Only the headphones and volume are remembered, and profiles do not include
  them.
- **Stop** also turns listening off. Turning listening off or changing headphones never interrupts what you send.
- You cannot listen on VB-CABLE or on the main output, because your voice would be sent twice or loop back.
- If the headphones are unplugged, listening stops with an error and Discord keeps getting your voice. Plug them back in
  and press **Listen**. NineVox does not switch to another device, so your voice never comes out of the speakers
  unexpectedly.
- You hear yourself **slightly late**, like a very short echo. See below for how late. This delay is not added to what you
  send.
- NineVox has no feedback protection and cannot always tell speakers from headphones.

### How late you hear yourself

NineVox shows the delay from microphone to headphones next to the **Listen** button, and each part of it in
**Diagnostics**. Measured on December 29, 2026 with a USB microphone and a USB DAC that both only allow a 10 ms period:

| Latency setting | 0.3.0, measured | 0.3.1, measured |
|---|---|---|
| Balanced | 83 ms | 65 ms |
| Low | 81 ms | 65 ms |

- **Your numbers depend on your microphone, DAC or headphones, and drivers.** Many USB DACs and headsets do not allow a
  period shorter than 10 ms. With those, **Low** does not make listening faster than **Balanced**; it only shortens the
  path to Discord.
- About 20 of the 65 ms are Windows and the headphone driver. NineVox cannot reduce that part without taking the device
  away from Discord and games, so it does not try.
- **Low** has less safety margin. If the audio you send drops out 3 times within 60 seconds, NineVox falls back to
  Balanced by itself. If only the headphones drop out that often, listening alone keeps about 9 ms more audio in reserve
  until you turn it off.
- The measurement ends when Windows reports the sound as played. Delay inside the DAC, and the wireless part of Bluetooth
  headphones, cannot be measured by NineVox.
- Version 0.3.0 displayed 88 and 84 ms, slightly more than the real delay. The displayed number now matches the
  measurement.

## Change your voice

New in 0.4.0. The voice changer works while you talk, and Discord, OBS, listening, and recordings all get the changed voice.
It is off until you turn it on. While it is off, NineVox sounds the same and is as fast as 0.3.3.

1. Put on headphones, click the **Voice changer** card below the microphone on the desk, and press **Listen**.
2. Turn on **Enable voice changer** and choose **Deep voice** or **Fast female voice (DSP)**.
3. Pick a preset, then move the sliders while you talk.
4. Press **A · Original** and **B · Processed** to compare. A is your real voice.

| Direction | Presets | Sliders |
|---|---|---|
| **Deep voice** | Natural deep, Warm deep, Radio deep | Depth, Clarity, Chest resonance |
| **Fast female voice (DSP)** | Light female, Bright female, Anime/fun | Pitch, Formant (female), Brightness |

- **The female voice is fast signal processing, not AI.** It can sound fake or like a chipmunk, especially at high settings.
- **Extended range:** above 100% depth or 9 semitones of pitch, NineVox warns you that the voice may get muddy, distorted, or
  chipmunk-like.
- **Latency:** it adds 15 ms while it is on and nothing while it is off. A and B stay in step either way.
- The header shows **deep voice** or **female voice** while it is on. You can also turn it on or off from the tray menu.
- Profiles remember it. The built-in **Game**, **Meeting**, **Stream**, and **Keyboard Sound Test** profiles keep it off. To
  save your own voice, set it up and create a new profile.
- When NineVox opens, the voice changer is off unless the current profile was saved with it on. Your slider positions are kept.
- It works best with one person talking and little background noise. Whispering and hoarse or creaky speech change less and can
  sound rough. S and SH sounds stay as they are.
- The female presets were tuned with a low speaking voice. If your voice is already high, use less pitch and formant.
- Do not use it to impersonate someone or deceive listeners.

## AI female voice (experimental)

NineVox can send your cleaned-up voice to a separate process, `ninevox-beatrice.exe`, which loads an AI engine and a model **that you
download yourself** and returns the changed voice. New in 0.5.1: a [voice library](#voice-library) for several models.

**Current status:** Beatrice VST3 2.0.0-rc.3 with the JVS model runs in NineVox on one test PC; see [the measurements](#latency-and-load).
Those numbers say nothing about how it sounds. Judge the voice and how clear your words are by listening yourself.

### What you need

| Part | Where it comes from | Note |
|---|---|---|
| `ninevox-beatrice.exe` | Built with NineVox, next to `ninevox.exe` | NineVox code. Contains no part of Beatrice |
| Engine: **Beatrice VST3**, 64-bit Windows | The official site, <https://prj-beatrice.com/> | NineVox loads only Beatrice, not other VST plugins |
| A Beatrice 2 model, such as JVS | Download it yourself and read its terms | The JVS model is for personal, non-commercial use |

NineVox does not download, copy, or package the engine or the model. It does not use `beatrice.lib` or beatrice-client, because
permission for that library covers only the unmodified beatrice-client.

### Turn it on

1. Extract the Beatrice VST3 and the model into two folders on a local drive. You do not need to install the plugin.
2. Open **Voice changer** and choose **AI female voice (experimental)**.
3. In **AI voice engine**, choose **Beatrice VST3**, then pick the **Engine folder**. The card tells you if a file is missing.
4. In **Voice library**, press **Add model…**, pick the model folder, then press **Use**.
5. Press **Listen**, then turn on **Enable voice changer**. The engine loads once audio is running.
6. Pick a voice from the model and adjust **Pitch** and **Formant** while you talk. Voice 1 at +10 is only a starting point.

No engine yet? Choose **Connection test**. Your voice goes through the sidecar and comes back unchanged. NineVox always labels this
**AI engine not connected**.

### Voice library

The **Voice library** card is on the **Voice changer** page. Each entry is a model folder on your PC.

| To | Do this |
|---|---|
| Add a model | Press **Add model…** and pick its folder. It needs exactly one `.toml` file and all of its weight files |
| Switch models | Press **Use**, even while you talk. Listeners get the fallback while the new model loads, under a second on the test PC |
| Rename it or note its source | Press the pencil. Until you add a note, the card says **unknown — personal use only** |
| Keep it at the top | Press the star |
| Remove it | Press the trash can. **The files stay on disk**, and Ctrl+Z brings the entry back |

- **Each model keeps its own** voice, pitch, formant, and advanced settings. They come back when you switch to it again.
- A folder can be in the library only once. Two copies in different places are allowed, and NineVox points out that their name and size match.
- Each entry shows its number of voices, its size, and whether it is **ready to use**. The bottom of the card shows the size of the sidecar, the engine,
  and all models together.

**If a folder moves**, for example because drive `E:` became `D:`, NineVox looks for the same path on your other fixed drives and near the
NineVox folder. If exactly one place matches, it updates the path and tells you the new one. If several match, or it is not sure, it only
suggests them and you choose. It never scans a whole drive, and it does not look on network or USB drives.

### If the AI is slow, crashes, or is missing

- Listeners get **your processed voice**, or a **DSP voice** if you choose one under **While the AI cannot run, send**. If you switch from
  a DSP voice to AI while it is on, that DSP voice becomes the fallback.
- In real tests, ending the sidecar while it ran, or breaking the engine path, switched to the fallback in under 0.2 seconds. Ending the
  sidecar left no gap in the output.
- NineVox restarts the sidecar after 0.5, 1, and 2 seconds. After more than three failures in a minute it stops trying until you press
  **Try again** or turn the voice off and on.
- The microphone on the desk, the header, the tray, and **Overview** say what listeners are getting. The header text turns orange when the AI is not running.
- **Stop**, or turning the AI voice off, closes the sidecar. It also closes if NineVox exits or crashes.

### Latency and load

| Part | Delay |
|---|---|
| Waiting for the sidecar, two 10 ms frames | 20 ms |
| Beatrice 2.0.0-rc.3 | 38.2 ms, reported by the engine |

Measured on December 31, 2026 with the JVS model, switching the AI off and on within one session: 79.2 to 79.5 ms off and 136.9 to 137.7 ms on, so
it adds about **58 ms**. With the AI voice off, nothing is added. A and B stay in step either way.

An 11-minute run with a real microphone and headphones, muted, sent 69,757 frames. None were late or lost, and neither the output nor the
headphones dropped out. The engine needs 0.56 ms for each 10 ms frame (p99 0.79 ms, longest 1.56 ms). The sidecar uses about 6% of **one** CPU core
and 165 MB of RAM.

Your PC will give different numbers. The **AI latency and load** card shows yours.

### Discord

Open **User Settings > Voice & Video** and set **Input Profile** to **Studio**. Avoid **Voice Isolation**: it can cut words or distort the
changed voice.

### Good to know

- The AI voice is off when NineVox opens, unless the current profile was saved with it on **and** the engine and model files are
  still complete.
- Profiles remember which library model to use, plus the voice, pitch, formant, and fallback. The engine folder, the library, and your source
  notes stay in this PC's configuration and are never exported.
- The AI voice and the DSP voices never run on the same sound.
- A plugin is third-party software. It runs in its own process, so a crash does not take NineVox down, but it still has the rights of
  your Windows account. Use only files from the official site.

### Upgrading from 0.6.0

There is nothing to do. The settings file, profiles, and voice library keep their format, so you can also go back to 0.6.0 without losing
anything except a **Green** or **Blue** color, which 0.6.0 does not know. Seven things are different:

- **Start/Stop** moved from the top right to [the bottom of the desk's monitor](#start-and-stop). On other pages it is at the right end of the
  **Back to desk** row. **Profile** moved to the bottom left, and **Diagnostics** to the bottom right.
- NineVox [asks GitHub for a new version](#updates) when it opens, at most once every 24 hours. Earlier versions never went online.
- Clicking the body of the microphone no longer opens a page. Click the **Voice changer** card below it.
- The faders now show the level of each band over ±18 dB, like the EQ page. In 0.6.0 they showed the overall EQ curve over ±12 dB. That curve is
  now the faint line behind the faders.
- The **Use responsibly** note is now at the top of the Voice changer page.
- The PEQ band table is now ten columns, each with a vertical Gain fader. The values, limits, and graph are the same.
- The **System** color is gone. If you used it, the color becomes **NineVox**. Everything else stays, including the System theme and language.

### Upgrading from 0.5.1

There is nothing to do. The settings file keeps its format, so you can also go back to 0.5.1 without losing anything.

### Upgrading from 0.5.0

There is nothing to do. The model you were using becomes the first entry in the voice library and keeps its voice, pitch, and formant.

You can go back to 0.5.0: it keeps using the selected model, but drops the library list the next time it saves. To keep the list, copy
`data\config.json` somewhere else first.

### Upgrading from 0.4.1

There is nothing to convert. Old settings, snapshots, and profiles open with the AI voice off. You can go back to 0.4.1: it ignores the
AI settings, sends your own voice, and removes them the next time it saves.

### Upgrading from 0.4.0

There is nothing to convert, and your **Listening volume** stays where it is. If you go back to 0.4.0, it lowers any
**Listening volume** above 0 dB to 0 dB; everything else stays the same.

### Upgrading from 0.3.3

There is nothing to convert. Your settings, snapshots, and profiles open with the voice changer off.

You can also go back: exit NineVox and open 0.3.3. It ignores the voice changer settings and removes them from
`data\config.json` the next time it saves. Profiles exported from 0.4.0 can be imported into 0.3.3 the same way.

## Record a keyboard sound test

Make clean recordings to compare keyboards, switches, or keycaps. This is for recording files, not for sending key sounds
over Discord.

1. Apply the **Keyboard Sound Test** profile. If NineVox was first set up in Vietnamese, it is called **Soundtest bàn phím**.
   The sound test card appears at the top right of **Overview**.
2. Press **Start**. Press **Mute** if Discord or OBS should not hear the keys; the file still gets the sound.
3. Choose **10**, **30**, or **60 s** and, if you like, type a label such as `Q1 HMX Violet`.
4. Press **Record sound test** and let go of the mouse. NineVox counts down 3 seconds, then records. **Cancel** during the
   countdown leaves no file.
5. Stay quiet for a few seconds to capture the room, then type. The NineVox window ignores typing while it records.
6. Recording ends when time is up or when you press **Stop and save**. The result shows the file name, format, peak, and RMS,
   measured from the samples in the file.

Aim for a peak of -12 to -6 dBFS on your loudest key. Do a test take, set **Input gain** from the peak in the result, then
record again. Keep the gain and the microphone position the same for every file you compare.

- **Format:** WAV, 48 kHz, 24-bit PCM, saved as `recordings\ninevox-YYYYMMDD-HHMMSS-keyboard.wav` plus your label. Existing
  files are never overwritten.
- **Unprocessed:** with this profile the sound only passes through Input gain and a -1 dBFS safety limiter. NineVox does not
  normalize, dither, trim, or reduce noise. Output gain, Mute, and listening do not affect the file.
- **Windows effects are skipped.** Windows 11 can reduce microphone noise before any app gets the sound, which eats into key
  sounds. For an unprocessed recording NineVox opens a separate raw microphone stream and closes it afterwards. The level
  meter still shows the normal stream, so it can read lower than the file. If your microphone does not support raw streams,
  NineVox records the normal one and says so in the result.
- **Channels:** the file follows your microphone. One channel, or two identical ones, gives a mono file; two different
  channels give stereo. The result always says which. Stereo has only been checked with generated signals so far, not with a
  real stereo microphone.
- If you turn noise reduction, the gate, EQ, the compressor, or rumble reduction back on, the card warns you that the file is
  no longer unprocessed.
- If audio stops, the microphone is unplugged, or the disk fills up, the file keeps what was recorded and the result says
  **Interrupted**.
- If you stop early with the mouse, the click can end up at the end of the file.
- The next-profile hotkey also stops at this profile, where Discord hears you without noise reduction. Delete the profile if
  you do not need it; NineVox does not add it again.

### Upgrading from 0.3.2

The first time you open 0.3.3, NineVox adds the sound test profile to the end of your list, once. It adds nothing if you
already have a profile with that name or the same settings. Everything else stays as it was.

The old file is kept as `data\config.v5.json`. To go back to 0.3.2, exit NineVox and copy that file over `data\config.json`
before you open the old version. Profiles exported from 0.3.3 can be imported into 0.3.2.

## Pick an EQ preset

On the **EQ** page, choose a preset, then fine-tune it with the simple sliders. To change single bands, [drag the faders on the desk](#adjust-things-on-the-desk),
or choose **Advanced (PEQ)** and drag a point on the graph or the Gain fader in that band's column. Press **Listen** and switch between
presets while you talk to find the one that suits your voice.

- In 0.3.2 the presets and the Warmth, Clarity, Presence, and Air sliders are stronger, so the difference is easier to hear.
- The dB value at the end of each slider shows how much it boosts or cuts its main range. Warmth, Clarity, Presence, and Air
  reach ±8 dB; **Reduce rumble** reaches -12 dB and **Reduce hiss** -8 dB.
- NineVox does not even out the volume between presets. In a 10-second voice recording, Gaming came out about 3 dB quieter
  than Natural and Warm about 1 dB louder. Adjust **Output gain** if you need to.

### Upgrading from 0.3.1

Your settings are converted once, the first time you open 0.3.2:

- **Unchanged presets** switch to the new, stronger version, in your current settings and in every profile.
- **Sliders you moved yourself** keep almost the same sound. Their numbers get smaller because the new scale is stronger.
- **Your manual PEQ (Custom)** stays exactly as it was, and so do your devices, hotkeys, and all other settings.
- Old snapshots and exported profiles still open and follow the same rules.
- If you had moved the sliders to exactly the selected preset's own values, NineVox cannot tell the difference and treats them
  as the preset.

The old file is kept as `data\config.v4.json`. To go back to 0.3.1, exit NineVox and copy that file over `data\config.json`
before you open the old version. Profiles exported from 0.3.2 cannot be imported into 0.3.1.

## Good to know

- **A · Original** and **B · Processed** next to Mute let you compare your voice before and after processing.
- **Color** has three choices: **NineVox** (pink), **Green**, and **Blue**. Each one changes the whole window, including the desk, the glass
  effect, and the logo, in both Light and Dark. Older colors (System, Ahri, and the orange NineVox) become **NineVox**.
- To set a global hotkey, open **Settings**, press **Set keys**, hold Ctrl, Alt, or Shift on either side, press one or
  two main keys, then release everything to save. Esc cancels and keeps the old hotkey. Letters and numbers need Ctrl or
  Alt.
- Profile names, device names, file paths, and the original Windows error text in square brackets are never translated.
- The log file, `logs\ninevox.log`, is always in Vietnamese. **Copy report** on the **Diagnostics** page follows the
  language you chose.
- Noise reduction keeps every voice it hears, so it cannot remove other people or TV speech. Keyboard clicks are only
  partly reduced.
- Windows may already reduce noise on your microphone before NineVox gets it. To turn that off, open Windows **Settings >
  System > Sound**, select your microphone, and set **Audio enhancements** to **Off**.

## Updates

When it opens, NineVox asks GitHub whether there is a new version, **at most once every 24 hours**, even if the last attempt had no connection.
This runs in the background and does not slow down the window or the audio. To ask right away, press **Check for update** at the end of
**Settings**, next to About.

| Answer | Where you see it |
|---|---|
| A new version | A dot on the corner of **Settings** in the top row. Settings shows the version, **Open release page**, and **Download…** |
| You have the latest version, nothing has been released yet, or GitHub could not be reached | One line in the **Updates** card, with no pop-up |

**NineVox never downloads or installs anything by itself.** **Download…** first shows the file name, size, and source; the download starts only when
you press **Download** there. The file goes into `updates\`. If the release includes a `.sha256` file, NineVox checks the download against it and
deletes a file that does not match. If there is none, the card says that the file could not be verified.

To install, exit NineVox and extract the file over your current folder. Your settings are kept.

NineVox sends GitHub only a request for the release information, with the version you are running. Like any website, GitHub sees your IP address.
Your settings, device names, and audio are never sent.

To publish a release with its `.sha256` file, follow [the steps in the Vietnamese README](README.vi.md#phát-hành-một-bản). The repository is set by the
`REPOSITORY` constant in `src/update.rs`.

## Hotkeys with two main keys

A hotkey can use up to two main keys, such as `Ctrl+U+I`. To set it, hold Ctrl, press U, keep holding it and press I, then
release everything. When you use it, you can press U or I first. Holding the keys runs the action once; release at least
one main key and press it again to repeat.

- **While the hotkey is on, NineVox holds back both Ctrl+U and Ctrl+I**, even if you press only one of them, so other apps
  do not receive them. Otherwise, pressing Ctrl+U+I in a browser would open the page source every time. Plain U and I, and
  combinations such as Ctrl+Shift+U, still work normally. Pick keys you do not use on their own with that modifier.
- Two-key hotkeys with Alt also need Ctrl, such as `Ctrl+Alt+1+2`. With Alt alone, releasing it would open the active app's
  menu bar.
- `Ctrl+U` and `Ctrl+I` cannot be assigned to other actions while `Ctrl+U+I` is set.
- NineVox installs a Windows keyboard hook only while a two-key hotkey is on, and removes it as soon as the last one is
  turned off or cleared. The hook only compares keys with your hotkeys. It does not store, log, or send what you type.
- Two-key hotkeys do not work on UAC prompts or the lock screen, or while the active window runs as administrator and
  NineVox does not. Games with anti-cheat may block them; use a one-key hotkey there.
- If a two-key hotkey stops working after the PC was badly frozen, Windows may have removed the hook. Turn the hotkey off
  and on again in **Settings**.

## License

The **About** card at the end of **Settings** shows the version you are running, the author, and what NineVox does not include. Its
**Third-party licenses** button opens `THIRD-PARTY-NOTICES.md`, which has to be next to `ninevox.exe`.

NineVox's own code is under the [MIT License](LICENSE), by Quoc (Nanichoke).

Noise reduction uses [nnnoiseless](https://github.com/jneem/nnnoiseless), a Rust port of RNNoise, under BSD-3-Clause. If
you share `ninevox.exe`, include [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) and [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt), which has the full license text of every
library in the exe.

NineVox contains no part of Beatrice, the JVS model, or VB-CABLE, and is not affiliated with Project Beatrice or VB-Audio. `ninevox-beatrice.exe` is
NineVox's own code; it only loads an engine that is already on your PC. Beatrice and each model have their own terms, which you accept yourself when you
download them. **Permission from Project Beatrice is still pending and nothing has been granted, so NineVox does not distribute the engine or any model.** Using the
official `beatrice.lib` or distributing anything together with Beatrice needs their permission first.
