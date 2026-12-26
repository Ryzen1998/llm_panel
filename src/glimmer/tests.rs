use super::*;

fn argv<'a>(line: &'a str) -> Vec<&'a [u8]> {
    line.split(' ').map(str::as_bytes).collect()
}

/// The user's running engine, as /proc gives its command line.
const RUNS: &str = "./glimmer-exl3-cpp -m /h/local-llm/glimmer-exl3-cpp/models/honkware-uncensored-sc --draft-model /h/drafts/assistant --draft 7 --ctx 262144 --chunk 256 --kv Q4 --cache-ram 8192 --vision ram --effort low --engine native --http cpp --port 8099";

#[test]
fn automatic_never_shortens_the_context() {
    assert_eq!(choose(Preset::Auto, Some(15_089)), Ok(Preset::Fast));
    assert_eq!(choose(Preset::Auto, Some(14_599)), Ok(Preset::Low));
    assert_eq!(choose(Preset::Auto, None), Ok(Preset::Fast));
    let why = choose(Preset::Auto, Some(9_000)).unwrap_err();
    assert_eq!(why, "Not enough memory on the graphics card: Low memory needs about 12.4 GB and 8.8 GB is free. Close what else uses the card.");
    for f in (0..16_000).step_by(100) {
        assert!(choose(Preset::Auto, Some(f)).is_err() || choose(Preset::Auto, Some(f)).unwrap().ctx() == 262_144);
    }
    // one the user picked is tried as it is
    assert_eq!(choose(Preset::Fast, Some(9_000)), Ok(Preset::Fast));
    assert_eq!(choose(Preset::Safe, Some(9_000)), Ok(Preset::Safe));
}

#[test]
fn a_running_engine_is_known_by_its_command_line() {
    let a = argv(RUNS);
    assert!(is_server(&a, 8099) && !is_server(&a, 8080));
    assert_eq!(Preset::of_args(&a), Some(Preset::Fast));
    assert_eq!(Preset::of_args(&argv(&RUNS.replace("--draft 7", "--draft 0"))), Some(Preset::Low));
    assert_eq!(Preset::of_args(&argv(&RUNS.replace("262144", "32768"))), Some(Preset::Safe));
    // what only names it isn't it
    for other in ["vim /h/local-llm/glimmer-exl3-cpp/glimmer-exl3-cpp", "tail -f glimmer-exl3-cpp -m x --port 8099", "./glimmer-exl3-cpp --version", "bash start-glimmer.sh"] {
        assert!(!is_server(&argv(other), 8099), "{other}");
    }
    // the presets and the command line agree
    for p in [Preset::Fast, Preset::Low, Preset::Safe] {
        let env: std::collections::HashMap<_, _> = p.env().into_iter().collect();
        let line = format!("./glimmer-exl3-cpp -m x --draft {} --ctx {}", env["DRAFT_MAX"], env["CTX"]);
        assert_eq!((Preset::of_args(&argv(&line)), env["CTX"].parse().ok()), (Some(p), Some(p.ctx())));
    }
}

#[test]
fn an_early_end_is_told_in_plain_words() {
    assert_eq!(fault("…\ntorch.OutOfMemoryError: CUDA out of memory. Tried to allocate 2 GiB"), Fault::NoRoom);
    // (what the loader says when the card fills up while it loads: seen with the real one)
    assert_eq!(fault("RuntimeError: Insufficient VRAM in split for model and cache"), Fault::NoRoom);
    assert_eq!(fault("OSError: [Errno 98] Address already in use"), Fault::Port);
    let said = |log| match fault(log) {
        Fault::Said(s) => s,
        f => panic!("{f:?}"),
    };
    assert!(said("  File serve.py, in lock_instance\nBlockingIOError: [Errno 11]").contains("already running"));
    assert_eq!(said("x\nglimmer-exl3-cpp: error: no such model folder\n"), "Glimmer didn't start: no such model folder");
    assert!(said("").contains("The log says why"));
}

#[test]
fn what_the_folder_lacks_is_named() {
    let home = std::env::temp_dir().join(format!("glimmer-missing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let made = platform::command("python3").args(["-B", concat!(env!("CARGO_MANIFEST_DIR"), "/../tests/glimmer/stand_in.py"), "--make"]).arg(&home).status().unwrap();
    assert!(made.success());
    let d = home.join("local-llm").join(FOLDER);
    assert_eq!(missing(&d), Vec::<&str>::new());
    assert_eq!(key_in(&d), None);
    std::fs::write(d.join(".work/tabby/api_tokens.yml"), r#"{"api_key": "abc", "admin_key": "x"}"#).unwrap();
    assert_eq!(key_in(&d).as_deref(), Some("abc"));
    // a download that stopped half way isn't the model
    let shard = d.join(MODEL).join("model-2.safetensors");
    let whole = std::fs::read(&shard).unwrap();
    std::fs::write(&shard, &whole[..whole.len() - 1]).unwrap();
    assert_eq!(missing(&d), ["the model"]);
    std::fs::remove_file(d.join("native/glimmer_loop.so")).unwrap();
    std::fs::remove_file(d.join("drafts/assistant/config.json")).unwrap();
    assert_eq!(missing(&d), ["the built engine", "the model", "the drafter"]);
    assert_eq!(missing_words(&missing(&d)), "Glimmer's folder isn't complete: the built engine, the model and the drafter are missing in ~/local-llm/glimmer-exl3-cpp");
    // (Windows has no start script)
    assert_eq!(missing(&home.join("nowhere")).len(), if platform::WINDOWS { 5 } else { 6 });
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn its_answers_are_read() {
    assert_eq!(context_in(r#"{"data":[{"id":"x","meta":{"n_ctx":32768},"max_model_len":32768}]}"#), Some(32_768));
    assert_eq!(context_in(r#"{"detail":"Invalid API key"}"#), None);
    let dir = std::env::temp_dir().join(format!("glimmer-logs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let put = |t: &str| std::fs::write(dir.join("2026-12-22_1.log"), t).unwrap();
    put("a | INFO     | started\n");
    assert_eq!(last_request(&dir), None);
    put("15:22:36.002 | INFO     | #3 chat/completions (stream): x\nb\n");
    let one = last_request(&dir);
    assert!(one.is_some() && one == last_request(&dir));
    put("15:22:36.002 | INFO     | #3 chat/completions (stream): x\n15:23:36.002 | INFO     | #4 completions: x\n");
    assert_ne!(last_request(&dir), one);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The profile is one an older LocalLM reads (it knows no `preset`), and an old one is no Glimmer.
#[test]
fn the_profile_is_an_ordinary_one() {
    let p = profile();
    assert!(p.is_glimmer() && !p.is_remote && p.start_ctx(65_536) == 262_144);
    assert_eq!(p.api_model_id(), "honkware-uncensored-sc");
    let old: ModelProfile = serde_json::from_str(r#"{"name":"Qwen4","model":"Qwen4.basalt","use_script":true,"port":8080}"#).unwrap();
    assert!(!old.is_glimmer() && old.preset == "" && old.start_ctx(65_536) == 65_536);
    let safe = ModelProfile { preset: "safe".into(), ..profile() };
    assert_eq!(safe.start_ctx(1), 32_768);
    assert!(!ModelProfile { model: "glimmer-exl3-cpp-old/x".into(), ..profile() }.is_glimmer());
}

#[test]
fn it_goes_by_its_own_name() {
    let names = ["Muse Glimmer 1.5 30B", "Glimmer", "Qwen4 35B Unbound", "Muse Spark", ""];
    assert_eq!(names.map(short_name), ["Glimmer", "Glimmer", "Qwen4", "Muse", ""]);
}

/// Out of memory in the picture code, and only there.
#[test]
fn a_picture_that_did_not_fit_is_told_from_the_log() {
    let t = |inside: &str, what: &str| format!("HTTP handler error\nTraceback (most recent call last):\n  File \"a.py\", line 5, in {inside}\n    x = y\n{what}\n");
    let full = "torch.OutOfMemoryError: CUDA out of memory. Tried to allocate 379.69 MiB.";
    assert!(says_picture_didnt_fit(&t("get_image_embeddings", full)));
    assert!(says_picture_didnt_fit(&(t("generate", "ValueError: x") + &t("video_pair", full))));
    assert!(!says_picture_didnt_fit(&t("get_image_embeddings", "OSError: image file is truncated")));
    assert!(!says_picture_didnt_fit(&t("generate", full)));
    assert!(!says_picture_didnt_fit(&(t("get_image_embeddings", "OSError: x") + &t("generate", full))));
    assert!(!says_picture_didnt_fit(""));
    // the limits: Automatic is Fast's, whichever of its two it takes
    assert_eq!(Preset::Auto.picture_blocks(), Preset::Fast.picture_blocks());
    assert!(!Preset::Low.no_room_for_picture().contains("start Glimmer"));
    assert_eq!((profile().picture_preset(), ModelProfile::default().picture_preset()), (Some(Preset::Auto), None));
}
