//! Markdown parsed into blocks and spans, with no drawing: the terminal UI (`tui.rs`, in the
//! `locallm` command) prints them. (The window has its own reader, `qt/src/markdown.rs`.)
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

#[derive(Clone, Default, Debug)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub math: bool,
    pub strike: bool,
    pub url: Option<String>,
}

#[derive(Debug)]
pub enum Block {
    Para(Vec<Span>),
    Heading(u8, Vec<Span>),
    Code { lang: String, code: String },
    Math(String),
    Quote(Vec<Block>),
    List { start: Option<u64>, items: Vec<Vec<Block>> },
    Rule,
    Table { rows: Vec<Vec<Vec<Span>>>, header: bool },
}

enum F {
    Root(Vec<Block>),
    Quote(Vec<Block>),
    List(Option<u64>, Vec<Vec<Block>>),
    Item(Vec<Block>),
    Para(Vec<Span>),
    Heading(u8, Vec<Span>),
    Code(String, String),
    Table(Vec<Vec<Vec<Span>>>, bool),
    Row(Vec<Vec<Span>>),
    Cell(Vec<Span>),
}

#[derive(Default)]
struct Style {
    bold: u32,
    italic: u32,
    strike: u32,
    urls: Vec<String>,
}

fn push_block(st: &mut [F], b: Block) {
    if let Some(F::Root(v) | F::Quote(v) | F::Item(v)) = st.last_mut() {
        v.push(b);
    }
}

fn close_para(st: &mut Vec<F>) {
    if matches!(st.last(), Some(F::Para(_))) {
        if let Some(F::Para(s)) = st.pop() {
            if s.iter().any(|x| !x.text.trim().is_empty()) {
                push_block(st, Block::Para(s));
            }
        }
    }
}

fn inline(st: &mut Vec<F>, span: Span) {
    match st.last_mut() {
        Some(F::Para(s) | F::Heading(_, s) | F::Cell(s)) => s.push(span),
        Some(F::Code(_, c)) => c.push_str(&span.text),
        Some(F::Table(..) | F::Row(_) | F::List(..)) => {}
        _ => st.push(F::Para(vec![span])),
    }
}

/// Most quote/list/item containers kept open at once (a list level is two: list + item).
/// Deeper nesting is flattened into the innermost kept container, so pathological input like
/// `- - - - …` or `>>>>…` can't recurse the renderer into a stack overflow.
pub const MAX_NEST: usize = 24;

fn is_container(f: &F) -> bool {
    matches!(f, F::Quote(_) | F::List(..) | F::Item(_))
}

pub fn parse(text: &str) -> Vec<Block> {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);
    opts.insert(Options::ENABLE_MATH);
    let mut st = vec![F::Root(vec![])];
    let mut sty = Style::default();
    // containers skipped because of MAX_NEST; their End events are swallowed in LIFO order
    let mut flattened = 0usize;
    let nest = |st: &[F]| st.iter().filter(|f| is_container(f)).count();
    let span = |t: &str, s: &Style, code: bool| Span {
        text: t.to_string(),
        bold: s.bold > 0,
        italic: s.italic > 0,
        strike: s.strike > 0,
        url: s.urls.last().cloned(),
        code,
        math: false,
    };
    for ev in Parser::new_ext(text, opts) {
        match ev {
            // a list is only kept with room for its items, and an item of a kept list is always kept
            Event::Start(t @ (Tag::BlockQuote(_) | Tag::List(_) | Tag::Item))
                if flattened > 0 || (!matches!(t, Tag::Item) && nest(&st) + if matches!(t, Tag::List(_)) { 2 } else { 1 } > MAX_NEST) =>
            {
                close_para(&mut st);
                flattened += 1;
            }
            Event::End(TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::Item) if flattened > 0 => {
                close_para(&mut st);
                flattened -= 1;
            }
            Event::Start(tag) => match tag {
                Tag::Paragraph => {
                    close_para(&mut st);
                    st.push(F::Para(vec![]));
                }
                Tag::Heading { level, .. } => {
                    close_para(&mut st);
                    st.push(F::Heading(level as u8, vec![]));
                }
                Tag::BlockQuote(_) => {
                    close_para(&mut st);
                    st.push(F::Quote(vec![]));
                }
                Tag::CodeBlock(kind) => {
                    close_para(&mut st);
                    let lang = match kind {
                        CodeBlockKind::Fenced(info) => info.split_whitespace().next().unwrap_or("").to_string(),
                        CodeBlockKind::Indented => String::new(),
                    };
                    st.push(F::Code(lang, String::new()));
                }
                Tag::List(start) => {
                    close_para(&mut st);
                    st.push(F::List(start, vec![]));
                }
                Tag::Item => {
                    close_para(&mut st);
                    st.push(F::Item(vec![]));
                }
                Tag::Table(_) => {
                    close_para(&mut st);
                    st.push(F::Table(vec![], false));
                }
                Tag::TableHead | Tag::TableRow => st.push(F::Row(vec![])),
                Tag::TableCell => st.push(F::Cell(vec![])),
                Tag::Emphasis => sty.italic += 1,
                Tag::Strong => sty.bold += 1,
                Tag::Strikethrough => sty.strike += 1,
                Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. } => sty.urls.push(dest_url.to_string()),
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Paragraph => close_para(&mut st),
                TagEnd::Heading(_) => {
                    if let Some(F::Heading(l, s)) = st.pop() {
                        push_block(&mut st, Block::Heading(l, s));
                    }
                }
                TagEnd::BlockQuote(_) => {
                    close_para(&mut st);
                    if let Some(F::Quote(v)) = st.pop() {
                        push_block(&mut st, Block::Quote(v));
                    }
                }
                TagEnd::CodeBlock => {
                    if let Some(F::Code(lang, mut code)) = st.pop() {
                        while code.ends_with('\n') {
                            code.pop();
                        }
                        push_block(&mut st, Block::Code { lang, code });
                    }
                }
                TagEnd::List(_) => {
                    close_para(&mut st);
                    if let Some(F::List(start, items)) = st.pop() {
                        push_block(&mut st, Block::List { start, items });
                    }
                }
                TagEnd::Item => {
                    close_para(&mut st);
                    if let Some(F::Item(v)) = st.pop() {
                        if let Some(F::List(_, items)) = st.last_mut() {
                            items.push(v);
                        }
                    }
                }
                TagEnd::TableHead | TagEnd::TableRow => {
                    if let Some(F::Row(r)) = st.pop() {
                        if let Some(F::Table(rows, header)) = st.last_mut() {
                            if matches!(tag, TagEnd::TableHead) {
                                *header = true;
                            }
                            rows.push(r);
                        }
                    }
                }
                TagEnd::TableCell => {
                    if let Some(F::Cell(c)) = st.pop() {
                        if let Some(F::Row(r)) = st.last_mut() {
                            r.push(c);
                        }
                    }
                }
                TagEnd::Table => {
                    if let Some(F::Table(rows, header)) = st.pop() {
                        push_block(&mut st, Block::Table { rows, header });
                    }
                }
                TagEnd::Emphasis => sty.italic = sty.italic.saturating_sub(1),
                TagEnd::Strong => sty.bold = sty.bold.saturating_sub(1),
                TagEnd::Strikethrough => sty.strike = sty.strike.saturating_sub(1),
                TagEnd::Link | TagEnd::Image => {
                    sty.urls.pop();
                }
                _ => {}
            },
            Event::Text(t) => inline(&mut st, span(&t, &sty, false)),
            Event::Code(t) => inline(&mut st, span(&t, &sty, true)),
            Event::InlineMath(t) => {
                let mut sp = span(&pretty_math(&t), &sty, false);
                sp.math = true;
                inline(&mut st, sp);
            }
            Event::DisplayMath(t) => {
                close_para(&mut st);
                push_block(&mut st, Block::Math(t.trim().to_string()));
            }
            Event::Html(t) | Event::InlineHtml(t) => inline(&mut st, span(&t, &sty, false)),
            Event::SoftBreak => inline(&mut st, span(" ", &sty, false)),
            Event::HardBreak => inline(&mut st, span("\n", &sty, false)),
            Event::Rule => {
                close_para(&mut st);
                push_block(&mut st, Block::Rule);
            }
            Event::TaskListMarker(done) => inline(&mut st, span(if done { "☑ " } else { "☐ " }, &sty, false)),
            _ => {}
        }
    }
    // unwind anything left open (streaming text can end mid-block)
    while st.len() > 1 {
        close_para(&mut st);
        if st.len() <= 1 {
            break;
        }
        match st.pop() {
            Some(F::Code(lang, code)) => push_block(&mut st, Block::Code { lang, code }),
            Some(F::Heading(l, s)) => push_block(&mut st, Block::Heading(l, s)),
            Some(F::Quote(v)) => push_block(&mut st, Block::Quote(v)),
            Some(F::Item(v)) => {
                if let Some(F::List(_, items)) = st.last_mut() {
                    items.push(v);
                }
            }
            Some(F::List(start, items)) => push_block(&mut st, Block::List { start, items }),
            Some(F::Cell(c)) => {
                if let Some(F::Row(r)) = st.last_mut() {
                    r.push(c);
                }
            }
            Some(F::Row(r)) => {
                if let Some(F::Table(rows, _)) = st.last_mut() {
                    rows.push(r);
                }
            }
            Some(F::Table(rows, header)) => push_block(&mut st, Block::Table { rows, header }),
            _ => {}
        }
    }
    match st.pop() {
        Some(F::Root(v)) => v,
        _ => vec![],
    }
}

/// Convert common LaTeX math notation into clean readable Unicode.
pub fn pretty_math(input: &str) -> String {
    fn take_group(chars: &[char], i: &mut usize) -> String {
        while *i < chars.len() && chars[*i].is_whitespace() {
            *i += 1;
        }
        if *i >= chars.len() {
            return String::new();
        }
        if chars[*i] == '{' {
            *i += 1;
            let start = *i;
            let mut depth = 1usize;
            while *i < chars.len() && depth > 0 {
                if chars[*i] == '{' {
                    depth += 1;
                } else if chars[*i] == '}' {
                    depth -= 1;
                    if depth == 0 {
                        let s: String = chars[start..*i].iter().collect();
                        *i += 1;
                        return s;
                    }
                }
                *i += 1;
            }
            chars[start..].iter().collect()
        } else {
            let c = chars[*i];
            *i += 1;
            c.to_string()
        }
    }
    fn to_sup(s: &str) -> Option<String> {
        let mut out = String::new();
        for c in s.chars() {
            let mapped = match c {
                '0' => '⁰', '1' => '¹', '2' => '²', '3' => '³', '4' => '⁴',
                '5' => '⁵', '6' => '⁶', '7' => '⁷', '8' => '⁸', '9' => '⁹',
                '+' => '⁺', '-' => '⁻', '=' => '⁼', '(' => '⁽', ')' => '⁾',
                'n' => 'ⁿ', 'i' => 'ⁱ', 'x' => 'ˣ', 'y' => 'ʸ', 'k' => 'ᵏ', 'T' => 'ᵀ',
                ' ' => ' ',
                _ => return None,
            };
            out.push(mapped);
        }
        Some(out)
    }
    fn to_sub(s: &str) -> Option<String> {
        let mut out = String::new();
        for c in s.chars() {
            let mapped = match c {
                '0' => '₀', '1' => '₁', '2' => '₂', '3' => '₃', '4' => '₄',
                '5' => '₅', '6' => '₆', '7' => '₇', '8' => '₈', '9' => '₉',
                '+' => '₊', '-' => '₋', '=' => '₌', '(' => '₍', ')' => '₎',
                'a' => 'ₐ', 'e' => 'ₑ', 'h' => 'ₕ', 'i' => 'ᵢ', 'j' => 'ⱼ',
                'k' => 'ₖ', 'l' => 'ₗ', 'm' => 'ₘ', 'n' => 'ₙ', 'o' => 'ₒ',
                'p' => 'ₚ', 'r' => 'ᵣ', 's' => 'ₛ', 't' => 'ₜ', 'u' => 'ᵤ',
                'v' => 'ᵥ', 'x' => 'ₓ', ' ' => ' ',
                _ => return None,
            };
            out.push(mapped);
        }
        Some(out)
    }

    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    let mut out = String::new();
    while i < chars.len() {
        match chars[i] {
            '\\' => {
                i += 1;
                if i >= chars.len() {
                    break;
                }
                if !chars[i].is_alphabetic() {
                    match chars[i] {
                        ',' | ';' | ':' | '!' => out.push(' '),
                        '{' | '}' | '%' | '$' | '_' => out.push(chars[i]),
                        '\\' => out.push('\n'),
                        _ => {}
                    }
                    i += 1;
                    continue;
                }
                let start = i;
                while i < chars.len() && chars[i].is_alphabetic() {
                    i += 1;
                }
                let cmd: String = chars[start..i].iter().collect();
                match cmd.as_str() {
                    "frac" | "dfrac" | "tfrac" => {
                        let a = pretty_math(&take_group(&chars, &mut i));
                        let b = pretty_math(&take_group(&chars, &mut i));
                        let a_wrap = if a.contains(' ') { format!("({a})") } else { a };
                        let b_wrap = if b.contains(' ') { format!("({b})") } else { b };
                        out.push_str(&format!("{a_wrap}/{b_wrap}"));
                    }
                    "sqrt" => {
                        let g = pretty_math(&take_group(&chars, &mut i));
                        if g.chars().count() == 1 {
                            out.push_str(&format!("√{g}"));
                        } else {
                            out.push_str(&format!("√({g})"));
                        }
                    }
                    "text" | "mathrm" | "mathbf" | "mathit" | "operatorname" | "mathcal" | "boldsymbol" => {
                        out.push_str(&pretty_math(&take_group(&chars, &mut i)));
                    }
                    "mathbb" => {
                        let g = take_group(&chars, &mut i);
                        match g.as_str() {
                            "R" => out.push('ℝ'), "N" => out.push('ℕ'), "Z" => out.push('ℤ'),
                            "Q" => out.push('ℚ'), "C" => out.push('ℂ'), "E" => out.push('𝔼'),
                            "P" => out.push('ℙ'),
                            _ => out.push_str(&g),
                        }
                    }
                    "left" | "right" | "big" | "Big" | "bigg" | "Bigg" | "displaystyle" => {}
                    "quad" | "qquad" => out.push_str("  "),
                    "alpha" => out.push('α'), "beta" => out.push('β'), "gamma" => out.push('γ'),
                    "delta" => out.push('δ'), "epsilon" | "varepsilon" => out.push('ε'),
                    "zeta" => out.push('ζ'), "eta" => out.push('η'), "theta" | "vartheta" => out.push('θ'),
                    "iota" => out.push('ι'), "kappa" => out.push('κ'), "lambda" => out.push('λ'),
                    "mu" => out.push('μ'), "nu" => out.push('ν'), "xi" => out.push('ξ'),
                    "pi" => out.push('π'), "rho" => out.push('ρ'), "sigma" => out.push('σ'),
                    "tau" => out.push('τ'), "upsilon" => out.push('υ'), "phi" | "varphi" => out.push('φ'),
                    "chi" => out.push('χ'), "psi" => out.push('ψ'), "omega" => out.push('ω'),
                    "Gamma" => out.push('Γ'), "Delta" => out.push('Δ'), "Theta" => out.push('Θ'),
                    "Lambda" => out.push('Λ'), "Xi" => out.push('Ξ'), "Pi" => out.push('Π'),
                    "Sigma" => out.push('Σ'), "Phi" => out.push('Φ'), "Psi" => out.push('Ψ'),
                    "Omega" => out.push('Ω'),
                    "times" => out.push('×'), "cdot" => out.push('·'), "pm" => out.push('±'),
                    "mp" => out.push('∓'), "div" => out.push('÷'), "approx" => out.push('≈'),
                    "neq" | "ne" => out.push('≠'), "le" | "leq" => out.push('≤'),
                    "ge" | "geq" => out.push('≥'), "equiv" => out.push('≡'), "sim" => out.push('∼'),
                    "propto" => out.push('∝'), "infty" => out.push('∞'), "partial" => out.push('∂'),
                    "nabla" => out.push('∇'), "sum" => out.push('∑'), "prod" => out.push('∏'),
                    "int" => out.push('∫'), "iint" => out.push('∬'), "oint" => out.push('∮'),
                    "to" | "rightarrow" => out.push('→'), "leftarrow" => out.push('←'),
                    "Rightarrow" => out.push('⇒'), "Leftarrow" => out.push('⇐'),
                    "iff" | "Leftrightarrow" => out.push('⇔'), "mapsto" => out.push('↦'),
                    "in" => out.push('∈'), "notin" => out.push('∉'), "subset" => out.push('⊂'),
                    "subseteq" => out.push('⊆'), "supset" => out.push('⊃'), "supseteq" => out.push('⊇'),
                    "cup" => out.push('∪'), "cap" => out.push('∩'), "forall" => out.push('∀'),
                    "exists" => out.push('∃'), "emptyset" | "varnothing" => out.push('∅'),
                    "therefore" => out.push('∴'), "because" => out.push('∵'),
                    "dots" | "ldots" => out.push('…'), "cdots" => out.push('⋯'),
                    "circ" => out.push('∘'), "oplus" => out.push('⊕'), "otimes" => out.push('⊗'),
                    "land" | "wedge" => out.push('∧'), "lor" | "vee" => out.push('∨'),
                    "neg" | "lnot" => out.push('¬'), "degree" => out.push('°'),
                    "sin" | "cos" | "tan" | "log" | "ln" | "exp" | "lim" | "max" | "min" | "arg" | "det" | "mod" => {
                        out.push_str(&cmd);
                    }
                    _ => {
                        out.push('\\');
                        out.push_str(&cmd);
                    }
                }
            }
            '^' => {
                i += 1;
                let g = pretty_math(&take_group(&chars, &mut i));
                if let Some(sup) = to_sup(&g) {
                    out.push_str(&sup);
                } else {
                    out.push_str(&format!("^({g})"));
                }
            }
            '_' => {
                i += 1;
                let g = pretty_math(&take_group(&chars, &mut i));
                if let Some(sub) = to_sub(&g) {
                    out.push_str(&sub);
                } else {
                    out.push_str(&format!("_({g})"));
                }
            }
            '{' | '}' => {
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn depth(blocks: &[Block]) -> usize {
        blocks
            .iter()
            .map(|b| match b {
                Block::Quote(v) => 1 + depth(v),
                Block::List { items, .. } => 1 + items.iter().map(|i| depth(i)).max().unwrap_or(0),
                _ => 0,
            })
            .max()
            .unwrap_or(0)
    }

    #[test]
    fn nesting_is_capped() {
        let lists = parse(&"- ".repeat(20_000));
        assert!(depth(&lists) <= MAX_NEST, "{}", depth(&lists));
        let quotes = parse(&format!("{}deep", ">".repeat(20_000)));
        assert!(depth(&quotes) <= MAX_NEST, "{}", depth(&quotes));
        // shallow nesting is untouched
        let b = parse("- a\n  - b\n    - c\n\n> q\n>> r");
        assert_eq!(depth(&b[..1]), 3);
        assert_eq!(depth(&b[1..]), 2);
    }
}
