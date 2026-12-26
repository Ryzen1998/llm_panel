use super::*;

/// A made-up computer that has everything but the parts themselves.
pub(super) fn look() -> Look {
    Look::made_up(
        glimmer::Machine {
            gpu: Some(("NVIDIA GeForce RTX 5070 Ti".into(), 16303, "12.0".into())),
            cuda: Some(("/opt/cuda".into(), (13, 5))),
            compiler: true,
            git: true,
            curl: true,
            uv: true,
            ffmpeg: true,
            distro: "cachyos arch".into(),
            free: Some(400_000_000_000),
        },
        agent::Node::Ok("26.15.0".into()),
    )
}

const BOTH: Choice = Choice { qwen: true, glimmer: true, agent: true, opencode: false, ctx: 131072, running: false };

#[test]
fn what_is_ticked_at_first_fits_the_computer() {
    let ticked = |l: &Look| {
        let c = l.first_choice();
        (c.qwen, c.glimmer, c.agent, c.opencode)
    };
    let mut l = look();
    assert_eq!(ticked(&l), (true, false, true, false));
    // an older card with room: Glimmer; a small new one: Qwen4 only; none: just the agent
    l.machine.gpu = Some(("NVIDIA GeForce RTX 4090".into(), 24564, "8.9".into()));
    assert_eq!(ticked(&l), (false, true, true, false));
    assert!(l.refused(Part::Qwen).contains("RTX 4090"));
    l.machine.gpu = Some(("NVIDIA GeForce RTX 5070".into(), 12227, "12.0".into()));
    assert_eq!(ticked(&l), (true, false, true, false));
    assert!(l.refused(Part::Glimmer).contains("RTX 5070 has 12"));
    l.machine.gpu = None;
    assert_eq!(ticked(&l), (false, false, true, false));
    // a model that's here is enough, and what's here can't be chosen
    let mut l = look();
    l.here[2] = true;
    l.glimmer = glimmer::State::Installed;
    assert_eq!(ticked(&l), (false, false, true, false));
    assert_eq!(l.possible(&BOTH), Choice { glimmer: false, ..BOTH });
    // what wasn't finished comes back as it was
    l.unfinished = Some(Choice { qwen: true, running: true, ctx: 65536, ..Choice::default() });
    assert_eq!(l.first_choice(), Choice { qwen: true, ctx: 65536, ..Choice::default() });
}

#[test]
fn one_command_for_everything_that_is_missing() {
    let mut l = look();
    if platform::WINDOWS {
        // no commands there: pages for Glimmer's needs, and Node.js holds nothing up
        l.machine = glimmer::Machine { cuda: None, compiler: false, git: false, distro: String::new(), ..l.machine };
        l.node = agent::Node::Missing;
        let named: Vec<_> = l.missing(&BOTH).iter().map(|n| (n.key, n.link)).collect();
        assert_eq!(named, [("cuda", glimmer::CUDA_URL), ("compiler", glimmer::BUILD_TOOLS_URL), ("git", glimmer::GIT_URL)]);
        assert_eq!(l.command(&BOTH), "");
        assert!(!l.blocked(&BOTH) && l.blocked(&Choice { qwen: false, ..BOTH }) && !l.blocked(&Choice { agent: true, ..Choice::default() }));
        return;
    }
    assert_eq!((l.missing(&BOTH).len(), l.command(&BOTH), l.blocked(&BOTH)), (0, String::new(), false));
    l.machine = glimmer::Machine { cuda: None, compiler: false, git: false, ..l.machine };
    l.node = agent::Node::Missing;
    assert_eq!(l.command(&BOTH), "sudo pacman -S --needed cuda gcc git nodejs npm");
    // Qwen4 can begin meanwhile; Glimmer or the agent alone can't
    assert!(!l.blocked(&BOTH) && l.blocked(&Choice { qwen: false, ..BOTH }) && l.blocked(&Choice { agent: true, ..Choice::default() }));
    // only for what's chosen
    let qwen = Choice { glimmer: false, ..BOTH };
    assert_eq!(l.command(&qwen), "sudo pacman -S --needed nodejs npm");
    assert!(!l.blocked(&qwen));
    l.node = agent::Node::Old("22.1.0".into());
    assert_eq!(l.command(&BOTH), "sudo pacman -Syu cuda gcc git nodejs npm");
    // Ubuntu: what it has in one command, the rest by its page
    l.machine.distro = "ubuntu debian".into();
    assert_eq!(l.command(&BOTH), "sudo apt install build-essential git");
    let links: Vec<&str> = l.missing(&BOTH).iter().filter(|n| n.fix.is_empty()).map(|n| n.link).collect();
    assert_eq!(links, [glimmer::CUDA_URL, agent::NODE_URL]);
    // a distribution nobody knows: no command, and everything is still named
    l.machine.distro = "gentoo".into();
    assert_eq!((l.command(&BOTH), l.missing(&BOTH).len()), (String::new(), 4));
}

#[test]
fn the_room_is_that_of_what_is_chosen() {
    let l = look();
    let of = |q, g, a| l.room_for(&Choice { qwen: q, glimmer: g, agent: a, ..Choice::default() });
    assert!(of(true, false, false) > 35_000_000_000);
    assert_eq!(of(true, true, true), of(true, false, false) + of(false, true, false) + of(false, false, true));
    assert_eq!(l.room_for(&Choice::default()), 0);
}

#[test]
fn everyday_failures_read_as_words_of_our_own() {
    for e in ["curl: (23) Failure writing: No space left on device", "npm failed: ENOSPC", "npm error code EDQUOT disk quota exceeded"] {
        assert!(plain(e.into(), None).starts_with("The disk is full"), "{e}");
    }
    for e in ["curl: (6) Could not resolve host: huggingface.co", "npm error code EAI_AGAIN", "Couldn't query Basalt releases: io: failed to lookup address information"] {
        assert!(plain(e.into(), None).starts_with("There's no connection"), "{e}");
    }
    assert_eq!(plain("x failed its checksum".into(), Some(9_000_000_000)), "x failed its checksum");
    assert_eq!(plain("Download cancelled (progress is saved and resumable).".into(), None), CANCELLED);
}
