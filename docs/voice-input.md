# Voice input

Talk instead of typing. Voice input turns speech into text on your own computer, shows you the words, and lets you fix them before they are used.

## Set it up

You need two free things:

1. `whisper-cli`, the command-line program from [whisper.cpp](https://github.com/ggml-org/whisper.cpp). Use version 1.7.6 or newer. Build it or install a package, and put it on your `PATH`.
2. A whisper.cpp model file. `ggml-base.bin` (about 150 MB) is a good start and covers many languages. `ggml-tiny.en.bin` (about 75 MB) is faster and only knows English.

To record, homeworky uses a program that is already on your system:

| System | Program | Notes |
| --- | --- | --- |
| Linux | `pw-record` (PipeWire), then `arecord` (ALSA), then `sox` | Most desktops have the first or second |
| macOS | `sox`, then `ffmpeg` | macOS has no command-line recorder. `brew install sox` adds one. macOS asks once for microphone access |
| Windows | `sox` | Windows has no command-line recorder. Put `sox.exe` on your `PATH` |

The macOS and Windows recorder commands follow each tool's documentation. They have not been tried on a real microphone yet.

## In the desktop app

Press **Talk** beside the assignment, an open question, a change request or a quiz answer.

- Hold it and let go to stop, or press once to start and once more to stop.
- A bar at the bottom says the microphone is on, for how long, and shows your voice moving.
- When you stop, the words appear. Fix any wrong word, or press **Read It Back** to hear them.
- **Use This** puts the words in the box. It does not send, save or start anything. You still press the button for that box.

If the program or model is missing, the same bar asks where they are.

## On the command line

```console
homeworky listen --file answer.wav --model ~/models/ggml-base.bin --remember
homeworky listen --record --seconds 15
```

The text goes to standard output and everything else to standard error. `--remember` saves the model and program paths in `config.json`. `--language es` sets the spoken language, which is English if you leave it out. The desktop app uses the language in the profile.

`--file` takes a 16-bit PCM WAV file of up to 120 seconds and 32 MB. Other formats are refused with a message.

## Privacy

- No sound leaves your computer. homeworky makes no network call for voice input and refuses a program or model path that is a network address, a URL or a network share.
- The recording is never written to disk. It stays in memory and goes to `whisper-cli` through a pipe, so there is no file to delete after success, failure, cancel or a crash.
- The microphone opens only when you press Talk or run `listen --record`. It closes when you stop, cancel, or reach 120 seconds.

homeworky cannot see what a program you installed does by itself. Use a `whisper-cli` you trust.

## Silence and noise

Speech models write sentences when nobody spoke. With silence, whisper.cpp's tiny model answers "you". homeworky guards against that three ways:

1. It measures the recording first. If nothing stands out from the background, the speech tool never runs.
2. It runs `whisper-cli` with a fixed language, non-speech tokens suppressed and the temperature retry off, as the tool's documentation advises.
3. It drops text the tool itself was unsure about, sound notes such as `[BLANK_AUDIO]`, known phantom lines such as "Thanks for watching", endless repeats, and text far too long for the sound that was there.

A loud sound that is not speech, such as music or a voice on television, can still produce words. That is why the words are always shown first.

## Limits

- Names, numbers and young children's voices are misheard more often. Check them.
- Very quiet speech over a loud, uneven background can be taken for noise. Try again closer to the microphone.
- There is no wake word and no always-on listening, on purpose.
