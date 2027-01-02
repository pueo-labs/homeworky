//! Voice input: recording checks, the speech tool, and every way it can go wrong.
//!
//! `fixtures/speech-sample.wav` is 2.6 seconds of President Kennedy's 1961 inaugural address,
//! a public domain work of the United States government.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use homeworky::cli;
use homeworky::listen::{
    Audio, ListenError, Recorder, SAMPLE_RATE, SpeechTool, clean_transcript, find_in_folders,
    is_network_address, speech_language,
};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("homeworky-voice-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    dir
}

fn sample() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/speech-sample.wav")
}

fn model(dir: &Path) -> PathBuf {
    let path = dir.join("ggml-test.bin");
    fs::write(&path, b"lmgg-and-the-rest").expect("model");
    path
}

/// Repeatable noise in -1..1 without a random number crate.
fn noise(n: usize) -> Vec<f32> {
    let mut x = 0x2545_F491u32;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            f32::from(u16::try_from(x >> 16).expect("16 bits")) / 32_768.0 - 1.0
        })
        .collect()
}

#[allow(clippy::cast_possible_truncation)]
fn audio(samples: impl Iterator<Item = f32>) -> Audio {
    Audio {
        sample_rate: SAMPLE_RATE,
        samples: samples.map(|s| s as i16).collect(),
    }
}

/// The words, and whether they came with a warning.
fn heard(raw: &str, seconds: f32) -> Option<(String, bool)> {
    clean_transcript(raw.as_bytes(), seconds).map(|t| (t.text, t.unsure))
}

fn sure(text: &str) -> (String, bool) {
    (text.to_owned(), false)
}

fn unsure(text: &str) -> (String, bool) {
    (text.to_owned(), true)
}

fn low(t: &str) -> String {
    format!("\u{1b}[7m{t}\u{1b}[0m")
}

fn medium(t: &str) -> String {
    format!("\u{1b}[4m{t}\u{1b}[0m")
}

fn high(t: &str) -> String {
    format!("\u{1b}[2m{t}\u{1b}[0m")
}

fn listen(args: &[&str], data: &Path) -> (u8, String, String) {
    let mut all = vec![
        "--data-dir".to_owned(),
        data.display().to_string(),
        "listen".into(),
    ];
    all.extend(args.iter().map(|a| (*a).to_owned()));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = cli::run(&all, &mut std::io::empty(), &mut out, &mut err);
    (
        code,
        String::from_utf8(out).expect("utf8"),
        String::from_utf8(err).expect("utf8"),
    )
}

#[test]
fn real_speech_counts_as_speech_and_silence_and_steady_noise_do_not() {
    let speech = Audio::read_wav(&sample()).expect("sample");
    assert!(
        (speech.seconds() - 2.6).abs() < 0.05,
        "{}",
        speech.seconds()
    );
    assert!(
        speech.speech_like_seconds() > 0.6,
        "{}",
        speech.speech_like_seconds()
    );

    let four = SAMPLE_RATE as usize * 4;
    let quiet_cases = [
        ("digital silence", audio(std::iter::repeat_n(0.0, four))),
        (
            "quiet room",
            audio(noise(four).into_iter().map(|n| n * 12.0)),
        ),
        ("fan", audio(noise(four).into_iter().map(|n| n * 2_000.0))),
        (
            "loud fan",
            audio(noise(four).into_iter().map(|n| n * 20_000.0)),
        ),
        ("constant offset", audio(std::iter::repeat_n(9_000.0, four))),
        ("nothing", audio(std::iter::empty())),
    ];
    for (name, clip) in quiet_cases {
        assert!(
            clip.speech_like_seconds() < 0.01,
            "{name}: {}",
            clip.speech_like_seconds()
        );
    }
}

#[test]
fn quiet_speech_over_a_fan_still_counts() {
    let speech = Audio::read_wav(&sample()).expect("sample");
    let hiss = noise(speech.samples.len());
    let mixed = Audio {
        sample_rate: speech.sample_rate,
        ..audio(
            speech
                .samples
                .iter()
                .zip(hiss)
                .map(|(s, n)| f32::from(*s) / 4.0 + n * 80.0),
        )
    };
    assert!(
        mixed.speech_like_seconds() > 0.4,
        "{}",
        mixed.speech_like_seconds()
    );
}

#[test]
fn invented_text_is_dropped_and_real_answers_are_kept() {
    for (raw, seconds) in [
        ("", 2.0),
        (" [BLANK_AUDIO]\n", 2.0),
        ("(wind blowing) *music*", 2.0),
        ("\u{266a}\u{266a}", 2.0),
        ("...", 2.0),
        ("Thanks for watching!", 2.0),
        ("Subtitles by the Amara.org community", 3.0),
        (" you", 0.2),
        ("Thank you.", 0.3),
        // A long sentence cannot come from a fifth of a second of sound.
        (
            "I am going to show you how to make a very simple card today.",
            0.2,
        ),
        (
            "I am going. I am going. I am going. I am going. I am going.",
            4.0,
        ),
    ] {
        assert_eq!(clean_transcript(raw.as_bytes(), seconds), None, "{raw:?}");
    }
    for (raw, seconds, want) in [
        (" Five\n", 0.2, "Five"),
        ("no", 0.18, "no"),
        ("Thank you.", 0.9, "Thank you."),
        (
            " There are five\n apples. [BLANK_AUDIO]",
            1.0,
            "There are five apples.",
        ),
        ("two two two two", 1.5, "two two two two"),
        (
            "Cinco manzanas y un \u{e1}rbol",
            1.2,
            "Cinco manzanas y un \u{e1}rbol",
        ),
        (
            "\u{4e94}\u{4e2a}\u{82f9}\u{679c}",
            0.8,
            "\u{4e94}\u{4e2a}\u{82f9}\u{679c}",
        ),
    ] {
        assert_eq!(heard(raw, seconds), Some(sure(want)));
    }
}

/// The pieces and confidences below are what whisper.cpp 1.9.6 gave for generated sounds.
#[test]
fn unsure_words_are_shown_with_a_warning_and_noise_words_are_dropped() {
    // A tune and knocking gave " you" at about 20 percent, silence at 42 to 49.
    assert_eq!(heard(&low(" you"), 3.0), None);
    assert_eq!(heard(&medium(" you"), 3.0), None);
    assert_eq!(heard(&high(" you"), 3.0), Some(sure("you")));
    let real = [
        high(" fellow"),
        high(" Americans"),
        low(","),
        medium(" ask"),
    ]
    .concat();
    assert_eq!(heard(&real, 3.0), Some(sure("fellow Americans, ask")));
    // A short real answer often gets a low score. The person decides.
    for answer in ["seven", "B", "three fourths", "A", "I", "Five"] {
        assert_eq!(heard(&low(answer), 0.3), Some(unsure(answer)));
        assert_eq!(heard(&medium(answer), 0.3), Some(unsure(answer)));
        assert_eq!(heard(&high(answer), 0.3), Some(sure(answer)));
    }
    // Hiss gave this, with the small words looking sure.
    let oil = [low(" I'm going"), high(" to"), low(" add"), low(" oil")].concat();
    assert_eq!(heard(&oil, 3.0), Some(unsure("I'm going to add oil")));
    // One character split between two styled pieces stays whole.
    let mut split = b"\x1b[2m\xe4\xba".to_vec();
    split.extend_from_slice(b"\x1b[0m\x1b[2m\x94\x1b[0m");
    assert_eq!(
        clean_transcript(&split, 1.0).map(|t| t.text).as_deref(),
        Some("\u{4e94}")
    );
    assert_eq!(clean_transcript(b"\x1b[", 1.0), None);
}

#[test]
fn maths_is_kept_whole_and_only_known_sound_notes_are_removed() {
    for said in [
        "5 * 3 equals 15",
        "5 * 3 * 2 equals 30",
        "f(x) equals 2x, and the point is (3, 4)",
        "the set [1, 2]",
        "an open ( bracket",
        "I like (most) music",
    ] {
        assert_eq!(heard(said, 3.0), Some(sure(said)));
    }
    for (raw, want) in [
        ("[BLANK_AUDIO] f(x) [ Silence ]", "f(x)"),
        ("(wind blowing) 5 * 3 *music*", "5 * 3"),
        ("seven (upbeat music)", "seven"),
    ] {
        assert_eq!(heard(raw, 3.0), Some(sure(want)));
    }
    // Nothing but an unknown remark may be a sound or an answer.
    assert_eq!(heard("(door slams)", 2.0), Some(unsure("(door slams)")));
    assert_eq!(heard("(3, 4)", 2.0), Some(sure("(3, 4)")));
}

#[test]
fn a_wav_written_to_a_pipe_has_no_size_and_still_reads() {
    let want = audio((0..400_i16).map(f32::from));
    for size in [0u32, u32::MAX] {
        let mut wav = want.to_wav();
        wav[40..44].copy_from_slice(&size.to_le_bytes());
        assert_eq!(Audio::parse_wav(&wav).as_ref(), Some(&want), "{size}");
    }
}

#[test]
fn programs_are_found_in_folders_that_are_not_on_the_path() {
    let dir = temp_dir("brew");
    let folders = [dir.join("missing"), dir.clone()];
    assert_eq!(find_in_folders("sox", &folders), None);
    fs::write(dir.join("sox"), "x").expect("write");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(find_in_folders("sox", &folders), None, "not a program");
        fs::set_permissions(dir.join("sox"), fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    assert_eq!(find_in_folders("sox", &folders), Some(dir.join("sox")));
    fs::remove_dir_all(dir).expect("clean up");
}

#[test]
fn network_addresses_are_refused_and_local_paths_are_not() {
    for bad in [
        "http://127.0.0.1:8080/inference",
        "https://example.com/model.bin",
        "HTTPS:example.com",
        "ws://host",
        "file:///etc/passwd",
        "//server/share/ggml-base.bin",
        r"\\server\share\ggml-base.bin",
        r"/\server\share\ggml-base.bin",
        r"\/server/share/ggml-base.bin",
        "example.com:8080",
        "localhost:8080/inference",
    ] {
        assert!(is_network_address(bad), "{bad}");
        let dir = temp_dir("net");
        for args in [(Some(Path::new(bad)), None), (None, Some(Path::new(bad)))] {
            let err = SpeechTool::resolve(args.0, args.1, "en").expect_err(bad);
            assert!(matches!(err, ListenError::Refused(_)), "{err}");
        }
        let _ = fs::remove_dir_all(dir);
    }
    for good in [
        "/opt/whisper/whisper-cli",
        r"C:\tools\whisper-cli.exe",
        "C:/models/ggml-base.bin",
        "models/ggml-base.bin",
        "ggml:base.bin",
    ] {
        assert!(!is_network_address(good), "{good}");
    }
}

#[test]
fn missing_tool_and_model_say_what_to_do() {
    let dir = temp_dir("missing");
    let some_file = model(&dir);
    let gone = dir.join("gone");

    let err = SpeechTool::resolve(Some(&gone), Some(&some_file), "en").expect_err("no tool");
    assert!(matches!(err, ListenError::MissingTool(_)) && err.needs_setup());
    assert!(err.to_string().contains("whisper.cpp"), "{err}");

    let err = SpeechTool::resolve(Some(&some_file), None, "en").expect_err("no model");
    assert!(matches!(err, ListenError::MissingModel(_)) && err.needs_setup());
    assert!(err.to_string().contains("ggml-base.bin"), "{err}");

    let page = dir.join("ggml-base.bin");
    fs::write(&page, "<html>Not found</html>").expect("write");
    let err = SpeechTool::resolve(Some(&some_file), Some(&page), "en").expect_err("bad model");
    assert!(err.to_string().contains("not a whisper.cpp model"), "{err}");

    let (code, out, err) = listen(
        &[
            "--file",
            &sample().display().to_string(),
            "--whisper-bin",
            &gone.display().to_string(),
        ],
        &dir.join("data"),
    );
    assert_eq!((code, out.as_str()), (1, ""));
    assert!(
        err.contains("was not found") && err.contains("stays on this computer"),
        "{err}"
    );
    fs::remove_dir_all(dir).expect("clean up");
}

#[test]
fn the_tool_gets_a_pinned_language_and_the_settings_against_invented_text() {
    let tool = SpeechTool {
        binary: "whisper-cli".into(),
        model: "m.bin".into(),
        language: speech_language("es-MX"),
    };
    let args: Vec<String> = tool
        .arguments()
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let line = args.join(" ");
    for want in [
        "--model m.bin",
        "--language es",
        "--suppress-nst",
        "--no-fallback",
        "--print-confidence",
        // Keeps the text on standard output when the sound comes from standard input.
        "--output-file unused",
        "--file -",
    ] {
        assert!(line.contains(want), "{line}");
    }
    for (raw, want) in [
        ("", "en"),
        ("auto", "en"),
        ("Spanish", "spanish"),
        ("--x", "en"),
        ("pt_BR", "pt"),
    ] {
        assert_eq!(speech_language(raw), want);
    }
}

#[test]
fn broken_and_oversized_audio_is_an_error_not_a_panic() {
    let good = audio((0..1600).map(|_| 100.0)).to_wav();
    assert_eq!(
        Audio::parse_wav(&good).expect("round trip").samples.len(),
        1600
    );
    for end in 0..44 {
        let _ = Audio::parse_wav(&good[..end]);
    }
    for at in 0..44 {
        for value in [0, 1, 0x7f, 0xff] {
            let mut bent = good.clone();
            bent[at] = value;
            let _ = Audio::parse_wav(&bent);
        }
    }
    // Stereo is mixed down.
    let mut stereo = good.clone();
    stereo[22] = 2;
    assert_eq!(
        Audio::parse_wav(&stereo).expect("stereo").samples.len(),
        800
    );

    let dir = temp_dir("audio");
    let long = dir.join("long.wav");
    fs::write(
        &long,
        audio(std::iter::repeat_n(0.0, SAMPLE_RATE as usize * 121)).to_wav(),
    )
    .expect("write");
    let err = Audio::read_wav(&long).expect_err("too long").to_string();
    assert!(err.contains("longer than 120 seconds"), "{err}");
    let text = dir.join("notes.wav");
    fs::write(&text, "hello").expect("write");
    assert!(
        Audio::read_wav(&text)
            .expect_err("text")
            .to_string()
            .contains("WAV")
    );
    assert!(Audio::read_wav(&dir).is_err());
    assert!(Audio::read_wav(&dir.join("none.wav")).is_err());
    fs::remove_dir_all(dir).expect("clean up");
}

#[test]
fn command_line_mistakes_get_the_usage_line() {
    let dir = temp_dir("usage");
    for args in [
        &[][..],
        &["--record", "--file", "a.wav"],
        &["--file"],
        &["--record", "--seconds", "0"],
        &["--record", "--seconds", "121"],
        &["--file", "a.wav", "--seconds", "5"],
        &["--nope"],
    ] {
        let (code, out, err) = listen(args, &dir);
        assert_eq!(code, 2, "{args:?}: {err}");
        assert!(out.is_empty() && !err.is_empty());
    }
    let (code, out, _) = listen(&["--help"], &dir);
    assert_eq!(code, 0);
    assert!(out.contains("--record"));
    fs::remove_dir_all(dir).expect("clean up");
}

#[test]
fn every_recorder_writes_raw_samples_to_a_pipe() {
    for recorder in [
        Recorder::PwRecord,
        Recorder::Arecord,
        Recorder::Sox,
        Recorder::FfmpegMac,
    ] {
        let args = recorder.arguments();
        assert_eq!(
            args.last(),
            Some(&"-"),
            "{recorder:?} must not write a file"
        );
        assert!(
            args.contains(&"16000") && args.contains(&"1"),
            "{recorder:?}"
        );
    }
    assert_ne!(Recorder::candidates(), []);
}

/// These run small shell scripts in place of the real programs.
#[cfg(unix)]
mod with_fake_programs {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Mutex, MutexGuard, PoisonError};
    use std::time::{Duration, Instant};

    use homeworky::listen::{MAX_RECORD_SECONDS, Recording};

    /// A script cannot run while another thread's new process still holds it open for writing.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    fn turn() -> MutexGuard<'static, ()> {
        ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn script(dir: &Path, body: &str) -> PathBuf {
        let path = dir.join("whisper-cli");
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("script");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
        path
    }

    fn files_under(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .expect("dir")
            .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_recorded_sample_becomes_text_and_settings_can_be_remembered() {
        let _turn = turn();
        let dir = temp_dir("ok");
        let data = dir.join("data");
        let model = model(&dir);
        // Proves the audio arrives whole on standard input and the keys are not passed on.
        let tool = script(
            &dir,
            &format!(
                "cat > '{0}/got.wav'\nenv > '{0}/env'\necho ' ask not what'\necho ' your country [BLANK_AUDIO]'",
                dir.display()
            ),
        );
        let file = sample().display().to_string();
        let (code, out, err) = listen(
            &[
                "--file",
                &file,
                "--model",
                &model.display().to_string(),
                "--whisper-bin",
                &tool.display().to_string(),
                "--remember",
            ],
            &data,
        );
        assert_eq!(code, 0, "{err}");
        assert_eq!(out, "ask not what your country\n");
        assert!(err.contains("Check this before you use it"), "{err}");
        let sent = Audio::read_wav(&dir.join("got.wav")).expect("sent audio");
        assert_eq!(sent, Audio::read_wav(&sample()).expect("sample"));
        // The second run needs no settings.
        let (code, out, err) = listen(&["--file", &file], &data);
        assert_eq!(
            (code, out.as_str()),
            (0, "ask not what your country\n"),
            "{err}"
        );
        assert_eq!(files_under(&data), ["config.json"], "no audio may be kept");
        fs::remove_dir_all(dir).expect("clean up");
    }

    #[test]
    fn silence_never_reaches_the_tool() {
        let _turn = turn();
        let dir = temp_dir("silence");
        let tool = SpeechTool {
            binary: script(
                &dir,
                &format!("touch '{}/ran'\necho 'Thank you.'", dir.display()),
            ),
            model: model(&dir),
            language: "en".into(),
        };
        let quiet = audio(
            noise(SAMPLE_RATE as usize * 3)
                .into_iter()
                .map(|n| n * 20.0),
        );
        let err = tool
            .transcribe(&quiet, &AtomicBool::new(false))
            .expect_err("silence");
        assert!(matches!(err, ListenError::NothingHeard), "{err}");
        assert!(!dir.join("ran").exists());
        fs::remove_dir_all(dir).expect("clean up");
    }

    #[test]
    fn a_failing_tool_reports_its_reason_and_cancel_is_quick() {
        let _turn = turn();
        let dir = temp_dir("fail");
        let speech = Audio::read_wav(&sample()).expect("sample");
        let mut tool = SpeechTool {
            binary: script(&dir, "echo 'model is broken' >&2\nexit 3"),
            model: model(&dir),
            language: "en".into(),
        };
        let err = tool
            .transcribe(&speech, &AtomicBool::new(false))
            .expect_err("fails");
        assert!(err.to_string().contains("model is broken"), "{err}");

        let slow = dir.join("slow");
        fs::create_dir(&slow).expect("mkdir");
        tool.binary = script(&slow, "exec sleep 30");
        let started = Instant::now();
        let err = tool
            .transcribe(&speech, &AtomicBool::new(true))
            .expect_err("cancelled");
        assert!(matches!(err, ListenError::Cancelled), "{err}");
        assert!(started.elapsed() < Duration::from_secs(10));
        fs::remove_dir_all(dir).expect("clean up");
    }

    #[test]
    fn recording_stops_on_request_and_at_the_limit() {
        let _turn = turn();
        // `yes` stands in for a microphone that never ends.
        let recording = Recording::start_command(Command::new("yes"), 1).expect("start");
        let started = Instant::now();
        while !recording.is_over() && started.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(recording.is_over());
        let audio = recording.stop();
        assert_eq!(
            audio.samples.len(),
            SAMPLE_RATE as usize,
            "one second and no more"
        );

        // Asking for more than the longest recording still stops at the longest.
        let recording =
            Recording::start_command(Command::new("yes"), MAX_RECORD_SECONDS * 50).expect("start");
        while !recording.is_over() && started.elapsed() < Duration::from_secs(60) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            recording.stop().samples.len(),
            (SAMPLE_RATE * MAX_RECORD_SECONDS) as usize
        );

        // A silent source that never ends is stopped by the person.
        let mut endless = Command::new("sleep");
        endless.arg("30");
        let recording = Recording::start_command(endless, 5).expect("start");
        assert!(!recording.is_over());
        let started = Instant::now();
        assert_eq!(recording.stop().samples, [] as [i16; 0]);
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_microphone_that_cannot_open_says_why() {
        let _turn = turn();
        let mut broken = Command::new("sh");
        broken.args(["-c", "echo 'no such device' >&2; exit 1"]);
        let err = Recording::start_command(broken, 5).expect_err("no device");
        assert!(matches!(err, ListenError::NoRecorder(_)));
        assert!(err.to_string().contains("no such device"), "{err}");
        let err = Recording::start_command(Command::new("/nonexistent/recorder"), 5)
            .expect_err("no program");
        assert!(matches!(err, ListenError::NoRecorder(_)));
    }

    /// A wrapper whose real program is a child that ignores the pipe.
    fn wrapper(dir: &Path, seconds: u32) -> Command {
        let mut cmd = Command::new("sh");
        cmd.args([
            "-c",
            &format!(
                "trap '' TERM; echo $$ > '{0}/pids'; sleep {seconds} & echo $! >> '{0}/pids'; wait; true",
                dir.display()
            ),
        ]);
        cmd
    }

    /// Waits for every process named in the file to be gone.
    fn all_gone(pids: &Path) -> bool {
        let pids = fs::read_to_string(pids).expect("pids");
        assert!(pids.lines().count() >= 2, "{pids}");
        let started = Instant::now();
        loop {
            let alive = pids.lines().any(|pid| {
                Command::new("sh")
                    .args(["-c", "kill -0 \"$1\" 2>/dev/null", "sh", pid])
                    .status()
                    .expect("sh")
                    .success()
            });
            if !alive {
                return true;
            }
            if started.elapsed() > Duration::from_secs(8) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_recorder_that_sends_nothing_still_stops_on_time() {
        let _turn = turn();
        let mut mute = Command::new("sleep");
        mute.arg("20");
        let recording = Recording::start_command(mute, 1).expect("start");
        let started = Instant::now();
        while !recording.is_over() {
            assert!(started.elapsed() < Duration::from_secs(10), "no time limit");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!((recording.seconds() - 1.0).abs() < 0.01);
    }

    #[test]
    fn stopping_or_dropping_ends_a_wrapper_and_what_it_started() {
        let _turn = turn();
        let dir = temp_dir("wrapper");
        let recording = Recording::start_command(wrapper(&dir, 15), 60).expect("start");
        let started = Instant::now();
        assert_eq!(recording.stop().samples, [] as [i16; 0]);
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "{:?}",
            started.elapsed()
        );
        assert!(all_gone(&dir.join("pids")));

        let recording = Recording::start_command(wrapper(&dir, 15), 60).expect("start");
        let started = Instant::now();
        drop(recording);
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "dropping must not hold up the window: {:?}",
            started.elapsed()
        );
        assert!(all_gone(&dir.join("pids")));
        fs::remove_dir_all(dir).expect("clean up");
    }

    #[test]
    fn a_recorder_gets_to_hand_over_its_last_sound() {
        let _turn = turn();
        let mut buffered = Command::new("sh");
        buffered.args([
            "-c",
            "trap 'head -c 3200 /dev/zero; exit 0' TERM; while :; do sleep 0.02; done",
        ]);
        let recording = Recording::start_command(buffered, 30).expect("start");
        assert_eq!(recording.stop().samples.len(), 1_600);
    }

    #[test]
    fn cancel_ends_a_wrapped_speech_tool_at_once() {
        let _turn = turn();
        let dir = temp_dir("cancel");
        let tool = SpeechTool {
            binary: script(
                &dir,
                &format!(
                    "echo $$ > '{0}/pids'\nsleep 20 &\necho $! >> '{0}/pids'\nwait",
                    dir.display()
                ),
            ),
            model: model(&dir),
            language: "en".into(),
        };
        let speech = Audio::read_wav(&sample()).expect("sample");
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        let work = {
            let cancel = std::sync::Arc::clone(&cancel);
            std::thread::spawn(move || tool.transcribe(&speech, &cancel))
        };
        let started = Instant::now();
        while fs::read_to_string(dir.join("pids")).map_or(0, |p| p.lines().count()) < 2 {
            assert!(started.elapsed() < Duration::from_secs(20), "never started");
            std::thread::sleep(Duration::from_millis(5));
        }
        let started = Instant::now();
        cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        let err = work.join().expect("join").expect_err("cancelled");
        assert!(matches!(err, ListenError::Cancelled), "{err}");
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(all_gone(&dir.join("pids")));
        fs::remove_dir_all(dir).expect("clean up");
    }

    #[test]
    fn killing_homeworky_ends_the_speech_tool() {
        let _turn = turn();
        let dir = temp_dir("killed");
        let tool = script(
            &dir,
            &format!(
                "echo $$ > '{0}/pids'\nsleep 20 &\necho $! >> '{0}/pids'\nwait",
                dir.display()
            ),
        );
        let mut cli = Command::new(env!("CARGO_BIN_EXE_homeworky"))
            .arg("--data-dir")
            .arg(dir.join("data"))
            .args(["listen", "--file"])
            .arg(sample())
            .arg("--model")
            .arg(model(&dir))
            .arg("--whisper-bin")
            .arg(tool)
            .spawn()
            .expect("homeworky");
        let started = Instant::now();
        while fs::read_to_string(dir.join("pids")).map_or(0, |p| p.lines().count()) < 2 {
            assert!(started.elapsed() < Duration::from_secs(20), "never started");
            std::thread::sleep(Duration::from_millis(5));
        }
        // The guard is started right after the tool.
        std::thread::sleep(Duration::from_millis(300));
        cli.kill().expect("kill");
        cli.wait().expect("wait");
        assert!(all_gone(&dir.join("pids")), "the tool outlived homeworky");
        fs::remove_dir_all(dir).expect("clean up");
    }

    #[test]
    fn an_unknown_language_is_named_instead_of_blaming_the_speaker() {
        let _turn = turn();
        let dir = temp_dir("language");
        // whisper-cli 1.9.6 says this and then reports success.
        let tool = SpeechTool {
            binary: script(&dir, "echo \"error: unknown language 'klingon'\" >&2"),
            model: model(&dir),
            language: "klingon".into(),
        };
        let err = tool
            .transcribe(
                &Audio::read_wav(&sample()).expect("sample"),
                &AtomicBool::new(false),
            )
            .expect_err("unknown");
        assert!(matches!(err, ListenError::ToolFailed(_)), "{err}");
        assert!(err.to_string().contains("klingon"), "{err}");
        fs::remove_dir_all(dir).expect("clean up");
    }

    #[test]
    fn an_unsure_answer_is_printed_with_a_warning() {
        let _turn = turn();
        let dir = temp_dir("unsure");
        let tool = script(&dir, "printf '\\033[7m seven\\033[0m\\n'");
        let (code, out, err) = listen(
            &[
                "--file",
                &sample().display().to_string(),
                "--model",
                &model(&dir).display().to_string(),
                "--whisper-bin",
                &tool.display().to_string(),
            ],
            &dir.join("data"),
        );
        assert_eq!((code, out.as_str()), (0, "seven\n"), "{err}");
        assert!(err.contains("not sure I heard this right"), "{err}");
        fs::remove_dir_all(dir).expect("clean up");
    }

    #[test]
    fn read_aloud_text_is_never_an_argument_or_a_command() {
        let _turn = turn();
        let dir = temp_dir("speak");
        let tool = script(
            &dir,
            &format!(
                "printf '%s' \"$*\" > '{0}/args'\ncat > '{0}/text'",
                dir.display()
            ),
        );
        let mut cmd = Command::new(tool);
        cmd.arg("--wait");
        let long = "word ".repeat(4_000);
        let text = format!("!-!QUIT my secret answer {long}");
        assert!(homeworky::read_aloud::speak_on_stdin(cmd, &text).expect("speak"));
        assert_eq!(
            fs::read_to_string(dir.join("args")).expect("args"),
            "--wait"
        );
        let spoken = fs::read_to_string(dir.join("text")).expect("text");
        assert!(spoken.starts_with("QUIT my secret answer word"));
        assert!(spoken.lines().all(|l| l.len() < 16_000), "one long line");
        assert!(spoken.ends_with('\n'));
        fs::remove_dir_all(dir).expect("clean up");
    }
}
