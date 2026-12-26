use super::*;

fn machine() -> Machine {
    Machine {
        gpu: Some(("NVIDIA GeForce RTX 5070 Ti".into(), 16303, "12.0".into())),
        cuda: Some(("/opt/cuda".into(), (13, 5))),
        compiler: true,
        git: true,
        curl: true,
        uv: true,
        ffmpeg: true,
        distro: "cachyos arch".into(),
        free: Some(100_000_000_000),
    }
}

#[test]
fn the_build_fits_the_card_and_the_toolkit() {
    if platform::WINDOWS {
        let with = |name: &str, cap: &str, v| plan(&Machine { gpu: Some((name.into(), 16303, cap.into())), cuda: Some((r"C:\Program Files\NVIDIA GPU Computing Toolkit\CUDA\v12.8".into(), v)), ..machine() });
        let p = with("NVIDIA GeForce RTX 5070 Ti", "12.0", (12, 8)).unwrap();
        assert_eq!((p.backend, p.torch, p.arch.as_str()), ("src", "cu128", "12.0"));
        assert_eq!(with("NVIDIA GeForce RTX 4080", "8.9", (12, 8)).unwrap().backend, "release");
        let e = with("NVIDIA GeForce RTX 5080", "12.0", (13, 5)).unwrap_err();
        assert!(e.contains("12.8. Version 13.5") && e.contains("beside it"), "its Windows build takes no other: {e}");
        return;
    }
    let with = |name: &str, cap: &str, v: (u32, u32)| plan(&Machine { gpu: Some((name.into(), 16303, cap.into())), cuda: Some(("/usr/local/cuda-12.8".into(), v)), ..machine() });
    let p = plan(&machine()).unwrap();
    assert_eq!((p.backend, p.torch, p.arch.as_str(), p.cuda.to_str()), ("src", "cu130", "12.0", Some("/opt/cuda")));
    let p = with("NVIDIA GeForce RTX 5080", "12.0", (12, 8)).unwrap();
    assert_eq!((p.backend, p.torch), ("src", "cu128"));
    let p = with("NVIDIA GeForce RTX 4080", "8.9", (12, 9)).unwrap();
    assert_eq!((p.backend, p.torch), ("release", "cu128"));
    assert!(with("NVIDIA GeForce RTX 4080", "8.9", (13, 5)).unwrap_err().contains("12.8. Version 13.5"));
    assert!(with("NVIDIA GeForce RTX 5080", "12.0", (12, 4)).unwrap_err().contains("12.4"));
    let small = plan(&Machine { gpu: Some(("NVIDIA GeForce RTX 5070".into(), 12282, "12.0".into())), ..machine() });
    assert!(small.unwrap_err().contains("16 GB"));
    for bad in ["/opt/cu$(da)", "/opt/a b", "cuda", "/opt/\"x"] {
        assert!(plan(&Machine { cuda: Some((bad.into(), (13, 5))), ..machine() }).is_err(), "{bad} would go into a script");
    }
}

#[test]
fn what_is_missing_comes_with_the_command_for_it() {
    if platform::WINDOWS {
        // no command: each has its maker's page, and what setup gets itself holds nothing up
        let l = needs(&Machine { gpu: machine().gpu, ..Machine::default() });
        let missing: Vec<_> = l.iter().filter(|n| n.state == "missing").map(|n| (n.key, n.link, n.fix.as_str())).collect();
        assert_eq!(missing, [("cuda", CUDA_URL, ""), ("compiler", BUILD_TOOLS_URL, ""), ("git", GIT_URL, ""), ("curl", "", "")]);
        return;
    }
    assert!(needs(&machine()).iter().all(|n| n.state == "ok" && n.fix.is_empty()));
    let bare = |distro: &str| needs(&Machine { gpu: machine().gpu, distro: distro.into(), ..Machine::default() });
    let of = |l: &[Need], k: &str| l.iter().find(|n| n.key == k).cloned().unwrap();
    let arch = bare("cachyos arch");
    assert_eq!((of(&arch, "cuda").state, of(&arch, "cuda").fix.as_str()), ("missing", "sudo pacman -S --needed cuda"));
    assert_eq!(of(&arch, "compiler").fix, "sudo pacman -S --needed gcc");
    assert_eq!((of(&arch, "uv").state, of(&arch, "ffmpeg").state), ("later", "optional"), "neither holds it up");
    let debian = bare("ubuntu debian");
    assert_eq!((of(&debian, "compiler").fix.as_str(), of(&debian, "cuda").fix.as_str()), ("sudo apt install build-essential", ""));
    assert_eq!(of(&debian, "cuda").link, CUDA_URL);
    assert!(bare("plan9").iter().all(|n| n.fix.is_empty()));
    // a toolkit that's there but doesn't fit is named, with no command that would bring the same one
    let old = needs(&Machine { cuda: Some(("/opt/cuda".into(), (12, 4))), ..machine() });
    assert!(of(&old, "cuda").state == "missing" && of(&old, "cuda").detail.contains("12.4") && of(&old, "cuda").fix.is_empty());
}

#[test]
fn the_list_of_files_is_whole() {
    let s = Source::real();
    assert_eq!((s.model_files.len(), s.drafter_files.len()), (15, 7));
    assert!(s.model_files.iter().chain(&s.drafter_files).all(|f| f.sha256.len() == 64 && f.bytes > 0 && !f.path.contains("..") && !f.path.starts_with('/')));
    assert_eq!(s.model_files.iter().filter(|f| f.path.ends_with(".safetensors")).map(|f| f.bytes).sum::<u64>(), 14_531_985_269);
    // everything: about 23 GB; more than the disk has is said
    let need = room_needed(&s, Path::new("/nowhere/glimmer"));
    assert!((21_000_000_000..25_000_000_000).contains(&need), "{need}");
    assert!(no_room(need, Some(9_900_000_000)).unwrap().contains("the disk has 9 GB free"));
    assert_eq!((no_room(need, Some(need)), no_room(need, None)), (None, None));
}

#[test]
fn small_things_are_read_right() {
    assert_eq!(nvcc_version("Cuda compilation tools, release 13.5, V13.5.79\n"), Some((13, 5)));
    assert_eq!(nvcc_version("nothing"), None);
    assert_eq!((ninja("[12/48] Building CXX object a.o"), ninja("[a/b]"), ninja("[9/3]"), ninja("x [1/2]")), (Some(0.25), None, None, None));
    assert_eq!((so_far(9), so_far(125)), ("9 s".to_string(), "2 min 5 s".to_string()));
}

#[test]
fn the_start_script_and_the_one_line() {
    let here = start_script(Path::new("/opt/cuda"));
    assert_eq!(here, include_str!("../start-glimmer.sh"), "on this kind of computer it's the script as it was written");
    assert!(start_script(Path::new("/usr/local/cuda-12.8")).contains("export CUDA_HOME=\"${CUDA_HOME:-/usr/local/cuda-12.8}\"\n"));
    let was = "    with socket.socket() as s:\n        s.bind((\"127.0.0.1\", a.port))\n    os.chdir(T)\n";
    let now = reuse_port(was).unwrap();
    assert_eq!(now, "    with socket.socket() as s:\n        s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)\n        s.bind((\"127.0.0.1\", a.port))\n    os.chdir(T)\n");
    assert_eq!((reuse_port(&now), reuse_port("something else")), (None, None), "once, and only where it belongs");
}
