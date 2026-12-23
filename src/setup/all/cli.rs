//! `locallm setup`: the wizard's page in the terminal. It asks what to install when it isn't told.
use super::super::CLI;
use super::{Choice, Ev, Look, Part, Sources, agent, glimmer, qwen_installed, run, unfinished};
use crate::store::Settings;
use std::io::{BufRead, Write};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::channel;

pub const OPTIONS: &str = "--model qwen|glimmer|both|none, --no-agent, --opencode, --ctx N, --yes, --force";

#[derive(Default, Debug, PartialEq)]
struct Asked {
    /// Qwen4, Glimmer; None: not said.
    models: Option<(bool, bool)>,
    no_agent: bool,
    opencode: bool,
    ctx: Option<u64>,
    yes: bool,
    force: bool,
}

fn parse(args: &[String]) -> Result<Asked, String> {
    let mut a = Asked::default();
    let mut it = args.iter();
    while let Some(w) = it.next() {
        match w.as_str() {
            // (that model alone, as `setup glimmer` always was)
            "glimmer" => {
                a.models = Some((false, true));
                a.no_agent = true;
            }
            "--model" => {
                a.models = Some(match it.next().map(String::as_str) {
                    Some("qwen") => (true, false),
                    Some("glimmer") => (false, true),
                    Some("both") => (true, true),
                    Some("none") => (false, false),
                    _ => return Err("--model takes qwen, glimmer, both or none".into()),
                });
            }
            "--no-agent" => a.no_agent = true,
            "--opencode" => a.opencode = true,
            // (what it was before it was left out by itself)
            "--no-opencode" => a.opencode = false,
            "--yes" | "-y" => a.yes = true,
            "--force" => a.force = true,
            "--ctx" => a.ctx = Some(it.next().and_then(|v| v.parse::<u64>().ok()).filter(|v| *v >= 4096).ok_or("--ctx needs a token count, e.g. --ctx 131072")?),
            other => return Err(format!("unknown option {other} (use {OPTIONS})")),
        }
    }
    Ok(a)
}

/// A line of the user's; None at the end of the input.
fn ask(words: &str, input: &mut dyn BufRead) -> Option<String> {
    print!("{words}");
    let _ = std::io::stdout().flush();
    let mut l = String::new();
    match input.read_line(&mut l) {
        Ok(n) if n > 0 => Some(l.trim().to_lowercase()),
        _ => {
            println!();
            None
        }
    }
}

fn gb(b: u64) -> f64 {
    b as f64 / 1e9
}

/// The choice, from the options or asked for.
fn choose(a: &Asked, look: &Look, input: &mut dyn BufRead) -> Result<Choice, String> {
    let mut c = Choice { agent: !a.no_agent, opencode: a.opencode, ctx: a.ctx.unwrap_or(look.ctx), ..Choice::default() };
    if let Some((q, g)) = a.models {
        for p in [(q, Part::Qwen), (g, Part::Glimmer)].iter().filter(|m| m.0).map(|m| m.1) {
            let no = look.refused(p);
            if !no.is_empty() {
                return Err(format!("{}: {no}", p.name()));
            }
        }
        (c.qwen, c.glimmer) = (q, g);
        return Ok(look.possible(&c));
    }
    if let Some(old) = look.unfinished.as_ref().map(|u| look.possible(u)).filter(|u| !u.is_empty()) {
        let names: Vec<&str> = Part::ALL.into_iter().filter(|p| *p != Part::Own && old.has(*p)).map(Part::name).collect();
        let on = a.yes || matches!(ask(&format!("Not finished yet: {}. Carry on with that? [Y/n] ", names.join(", ")), input).as_deref(), Some("" | "y" | "yes"));
        if on {
            return Ok(Choice { ctx: a.ctx.unwrap_or(old.ctx.max(4096)), opencode: old.opencode || a.opencode, agent: old.agent && !a.no_agent, ..old });
        }
    }
    let can = |p| !look.has(p) && look.refused(p).is_empty();
    let first = look.first_choice();
    match (can(Part::Qwen), can(Part::Glimmer)) {
        (false, false) => {}
        _ if a.yes => (c.qwen, c.glimmer) = (first.qwen, first.glimmer),
        (q, g) => {
            let mut offers: Vec<(&str, bool, bool)> = vec![];
            if q {
                offers.push(("Qwen4 35B", true, false));
            }
            if g {
                offers.push(("Muse Glimmer 1.5 30B", false, true));
            }
            if q && g {
                offers.push(("Both", true, true));
            }
            offers.push(("No model now", false, false));
            println!("Which model?");
            for (i, o) in offers.iter().enumerate() {
                println!("  {}  {}", i + 1, o.0);
            }
            let said = ask("[1] ", input).ok_or("Nothing was chosen. Say it with --model qwen, glimmer or both.")?;
            let n = if said.is_empty() { 1 } else { said.parse::<usize>().unwrap_or(0) };
            let o = n.checked_sub(1).and_then(|i| offers.get(i)).ok_or_else(|| format!("{said} isn't one of these. Nothing was changed."))?;
            (c.qwen, c.glimmer) = (o.1, o.2);
        }
    }
    Ok(look.possible(&c))
}

pub fn run_cli(args: &[String]) -> Result<(), String> {
    let stdin = std::io::stdin();
    run_with(args, &Sources::here()?, &mut stdin.lock())
}

pub fn run_with(args: &[String], src: &Sources, input: &mut dyn BufRead) -> Result<(), String> {
    let a = parse(args)?;
    // the window and the daemon keep settings in memory and would overwrite what setup saves
    let _lock = crate::daemon::take_lock()
        .ok_or_else(|| format!("LocalLM is running (the window or the daemon). Use Settings › Setup wizard there, or close the window or run `{CLI} stop`, then run this again."))?;
    let mut look = Look::now(src);
    look.force = a.force;
    let card = look.machine.gpu.as_ref().map_or("no NVIDIA card found".into(), |(n, mib, _)| format!("{n}, {:.0} GB", *mib as f64 / 1024.0));
    println!("Card   {card}\nRAM    {} GB\nDisk   {}\n", look.ram_gb, look.machine.free.map_or("unknown".into(), |f| format!("{:.0} GB free", gb(f).floor())));
    for p in Part::ALL.into_iter().filter(|p| *p != Part::Own) {
        let no = look.refused(p);
        let state = if look.has(p) { "installed".into() } else if no.is_empty() { format!("{:.1} GB", gb(p.size())) } else { "not here".into() };
        println!("  {:<22}{state:<11}{}", p.name(), if no.is_empty() { p.what() } else { &no });
    }
    println!();
    let c = choose(&a, &look, input)?;
    if c.is_empty() {
        for l in super::super::install_self()? {
            println!("{l}");
        }
        println!("Nothing else to install.");
        return Ok(());
    }
    let missing = look.missing(&c);
    if !missing.is_empty() {
        println!("Missing on this computer:");
        for n in &missing {
            println!("  {:<14}{}", n.name, n.detail);
            if n.fix.is_empty() {
                println!("  {:<14}{}", "", if n.link.is_empty() { "Install it with your system's package manager." } else { n.link });
            }
        }
        let cmd = look.command(&c);
        if !cmd.is_empty() {
            println!("\nInstall with:\n  {cmd}");
        }
        println!();
        if look.blocked(&c) {
            return Err("Something is missing (above). Install it and run this again.".into());
        }
    }
    let need = look.room_for(&c);
    let names: Vec<&str> = Part::ALL.into_iter().filter(|p| *p != Part::Own && c.has(*p)).map(Part::name).collect();
    println!("Will install: {}. It needs about {:.0} GB.", names.join(", "), gb(need).ceil());
    if c.glimmer {
        println!("Glimmer's engine is under the AGPL-3.0: {}\nIts model has terms of its own: {}", glimmer::ENGINE_URL, glimmer::MODEL_URL);
    }
    if let Some(e) = glimmer::no_room(need, look.machine.free) {
        return Err(e);
    }
    if !a.yes && !matches!(ask("Start? [Y/n] ", input).as_deref(), Some("" | "y" | "yes")) {
        println!("Nothing was changed.");
        return Ok(());
    }
    install(c, src)
}

fn install(c: Choice, src: &Sources) -> Result<(), String> {
    let mut s = Settings::load();
    if let Some(e) = &s.load_error {
        eprintln!("Warning: {e}");
    }
    let (tx, rx) = channel();
    let sources = src.clone();
    let worker = std::thread::spawn(move || run(&c, &Choice::default(), &sources, &tx, &Arc::new(AtomicBool::new(false))));
    let (mut open, mut last) = (false, String::new());
    let mut failed: Vec<String> = vec![];
    for ev in rx {
        if open && !matches!(ev, Ev::At(..)) {
            println!();
            open = false;
        }
        match ev {
            Ev::Began(p) => println!("\n{}", p.name()),
            Ev::At(_, f, d) => {
                let line = format!("  {:>3.0} %  {d}", f * 100.0);
                if line != last {
                    print!("\r{line}\x1b[K");
                    let _ = std::io::stdout().flush();
                    (open, last) = (true, line);
                }
            }
            Ev::Log(l) => println!("  {l}"),
            Ev::Ended(_, Ok(())) => {}
            Ev::Ended(p, Err(e)) => {
                println!("  {e}");
                failed.push(format!("{}: {e}", p.name()));
            }
            // (saved at once: what comes after it may fail)
            Ev::Qwen(p, ctx) => {
                qwen_installed(&mut s, p, ctx);
                s.save()?;
            }
            Ev::Glimmer => {
                glimmer::installed(&mut s);
                s.save()?;
            }
            Ev::Finished => break,
        }
    }
    let _ = worker.join();
    println!();
    if !failed.is_empty() {
        return Err(format!("Not everything was installed:\n  {}\nRun `{CLI} setup` again to carry on. What's here is kept.", failed.join("\n  ")));
    }
    debug_assert!(unfinished().is_none());
    println!("Done. Open LocalLM from the app menu, or run: {CLI}");
    if matches!(agent::state(&agent::folder()), agent::State::Installed(_)) {
        println!("The coding agent is on the Code screen.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Result<Asked, String> {
        parse(&s.split_whitespace().map(String::from).collect::<Vec<_>>())
    }

    #[test]
    fn the_options_say_what_to_install() {
        assert_eq!(p("--model both --opencode").unwrap(), Asked { models: Some((true, true)), opencode: true, ..Asked::default() });
        assert_eq!(p("glimmer --yes").unwrap(), Asked { models: Some((false, true)), no_agent: true, yes: true, ..Asked::default() });
        assert_eq!(p("--ctx 65536 --no-opencode").unwrap(), Asked { ctx: Some(65536), ..Asked::default() });
        for bad in ["--model", "--model llama", "--ctx 12", "--what"] {
            assert!(p(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn it_asks_only_for_what_can_be_had() {
        let look = super::super::tests::look();
        let c = |a: &str, said: &str| choose(&p(a).unwrap(), &look, &mut said.as_bytes());
        assert_eq!(c("", "\n").map(|c| (c.qwen, c.glimmer, c.agent, c.opencode)), Ok((true, false, true, false)));
        assert_eq!(c("", "3\n").map(|c| (c.qwen, c.glimmer)), Ok((true, true)));
        assert_eq!(c("--no-agent", "4\n").map(|c| c.is_empty()), Ok(true));
        assert!(c("", "9\n").unwrap_err().contains("isn't one of these"));
        assert!(c("", "").unwrap_err().contains("--model"), "nobody there to answer");
        // an older card: Glimmer is the only one offered, and Qwen4 by name says why not
        let mut old = look.clone();
        old.machine.gpu = Some(("NVIDIA GeForce RTX 4090".into(), 24564, "8.9".into()));
        let c = |a: &str, said: &str| choose(&p(a).unwrap(), &old, &mut said.as_bytes());
        assert_eq!(c("", "1\n").map(|c| (c.qwen, c.glimmer)), Ok((false, true)));
        assert!(c("--model qwen", "").unwrap_err().contains("RTX 50"));
        old.force = true;
        assert!(choose(&p("--model qwen").unwrap(), &old, &mut "".as_bytes()).unwrap().qwen, "--force");
        // what was begun is offered first
        let mut begun = look.clone();
        begun.unfinished = Some(Choice { glimmer: true, ctx: 65536, ..Choice::default() });
        let got = choose(&p("").unwrap(), &begun, &mut "y\n".as_bytes()).unwrap();
        assert_eq!((got.qwen, got.glimmer, got.agent, got.ctx), (false, true, false, 65536));
    }
}
