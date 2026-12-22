use super::*;

fn line(tex: &str) -> String {
    read(tex).unwrap_or_else(|| panic!("not read: {tex}")).join("\n")
}

#[test]
fn everyday_formulas_read_as_text() {
    let mut wrong = Vec::new();
    for (tex, want) in [
        (r" \frac{18}{12} ", "18/12"),
        (r"\frac{18}{12} = \frac{3}{2} = 1.5", "18/12 = 3/2 = 1.5"),
        (r"x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}", "x = (−b ± √(b² − 4ac))/(2a)"),
        (r"\frac{1}{2}x + 3", "(1/2)x + 3"),
        (r"\frac{1}{2} m v^2", "(1/2) m v²"),
        (r"x\frac{1}{2}", "x(1/2)"),
        (r"1\frac{1}{2}", "1½"),
        (r"3\frac{5}{7}", "3 5/7"),
        (r"\left(\frac{a}{b}\right)^2", "(a/b)²"),
        (r"\frac{\frac{a}{b}}{c}", "(a/b)/c"),
        (r"\frac{a}{\frac{b}{c}}", "a/(b/c)"),
        (r"\frac{a}{b}^2", "(a/b)²"),
        (r"\frac{dy}{dx} = 2x", "dy/dx = 2x"),
        (r"\frac{\partial^2 u}{\partial t^2}", "∂²u/∂t²"),
        (r"\frac{\text{distance}}{\text{time}}", "distance/time"),
        (r"\text{speed} = \frac{\text{total distance}}{\text{time}}", "speed = (total distance)/time"),
        (r"a^{10} \cdot b^{-3}", "a¹⁰ · b⁻³"),
        (r"e^{-x^2/2}", "e^(−x²/2)"),
        (r"e^{i\pi} + 1 = 0", "e^(iπ) + 1 = 0"),
        (r"2^n - 1", "2ⁿ − 1"),
        (r"x_1 + x_2 + \cdots + x_n", "x₁ + x₂ + ⋯ + xₙ"),
        (r"a_{i+1}^2", "aᵢ₊₁²"),
        (r"F_g", "F_g"),
        (r"V_{BC}", "V_BC"),
        (r"\sum_{i=1}^{n} i = \frac{n(n+1)}{2}", "∑ᵢ₌₁ⁿ i = n(n + 1)/2"),
        (r"\int_0^\infty e^{-x}\,dx = 1", "∫₀^∞ e⁻ˣ dx = 1"),
        (r"\lim_{x \to 0} \frac{\sin x}{x} = 1", "lim_(x→0) (sin x)/x = 1"),
        (r"\sqrt[3]{27} = 3", "∛27 = 3"),
        (r"\sqrt{2}x", "√(2)x"),
        (r"\sqrt{x+1}", "√(x + 1)"),
        (r"\sqrt{x}^2", "(√x)²"),
        (r"\alpha \beta \leq \Omega", "αβ ≤ Ω"),
        (r"\pi r^2 \approx 3.14 \times 4", "πr² ≈ 3.14 × 4"),
        (r"90^\circ", "90°"),
        (r"20\,^{\circ}\text{C}", "20 °C"),
        (r"5\% \text{ of } \$20", "5% of $20"),
        (r"1{,}000 \div 4", "1,000 ÷ 4"),
        (r"f'(x) = \cos(x)", "f′(x) = cos(x)"),
        (r"\sin^2\theta + \cos^2\theta = 1", "sin² θ + cos² θ = 1"),
        (r"\log_2 8 = 3", "log₂ 8 = 3"),
        (r"x \in \mathbb{R}, x \neq 0", "x ∈ ℝ, x ≠ 0"),
        (r"A^T A^{-1}", "Aᵀ A⁻¹"),
        (r"\binom{n}{k}", "(n choose k)"),
        (r"P(A \mid B) = \frac{P(A \cap B)}{P(B)}", "P(A | B) = P(A ∩ B)/P(B)"),
        (r"n! / 2", "n! / 2"),
        (r"-1 < x < 1", "−1 < x < 1"),
        (r"(-1, 2)", "(−1, 2)"),
        (r"9.81\ \mathrm{m/s^2}", "9.81 m/s²"),
        (r"f(x) = \begin{cases} x^2 & \text{if } x > 0 \\ 0 & \text{otherwise} \end{cases}", "f(x) = { x², if x > 0; 0, otherwise"),
        (r"\begin{pmatrix} 1 & 2 \\ 3 & 4 \end{pmatrix}", "(1 2; 3 4)"),
        (r"\begin{aligned} 2x + 3 &= 11 \\ 2x &= 8 \\[2pt] x &= 4 \end{aligned}", "2x + 3 = 11\n2x = 8\nx = 4"),
        (r"a = b \\ c = d", "a = b\nc = d"),
        (r"a \implies b", "a ⇒ b"),
        (r"|x - 1| = -x", "|x − 1| = −x"),
        (r"3 \cdot \frac{1}{4} = 0.75", "3 · 1/4 = 0.75"),
        (r"6 \div \frac{1}{2}", "6 ÷ (1/2)"),
    ] {
        let got = line(tex);
        if got != want {
            wrong.push(format!("{tex}\n  got  {got}\n  want {want}"));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    assert_eq!(line(r"\boxed{x = 4}"), format!("{BOX}x = 4{BOX_END}"));
}

#[test]
fn what_isnt_known_stays_as_written() {
    for tex in [r"\foo{x}", r"\begin{tikzpicture} x \end{tikzpicture}", r"\frac{1}", r"\frac{1}{2", "a } b", "{a", r"x^", r"\text{a $b$}", r"{a \\ b}", ""] {
        assert_eq!(read(tex), None, "{tex}");
    }
    let (md, f) = lift(r"So \[ \foo_a * b_c \] it is", false);
    assert_eq!((f.len(), f[0].raw.as_str(), f[0].lines.as_ref()), (1, r"\[ \foo_a * b_c \]", None), "{md}");
    // no input makes it panic or loop, whatever it's cut to
    let all = r"\left\{ \begin{cases} \frac{1}{\sqrt[3]{x}} & \text{é $} \\ x'_{a}^{b} \end{cases} \right. \hat{\vec{x}} & \\[ \not\in \xrightarrow[a]{b} \mathrm{kg}";
    for (a, _) in all.char_indices() {
        for (b, _) in all.char_indices().filter(|b| b.0 >= a) {
            let t = &all[a..b];
            let _ = read(t);
            let _ = lift(&["$$", t, "$$ $", t, "$ \\[", t].concat(), a % 2 == 0);
        }
    }
    for s in ["{", r"\frac", r"\sqrt{", r"\left(", "x^"] {
        let _ = read(&s.repeat(3000));
    }
}

fn untouched(s: &str) {
    let (out, f) = lift(s, false);
    assert!(f.is_empty() && out == s, "{s:?}: {f:?}");
}

#[test]
fn prices_variables_and_code_are_no_formulas() {
    for s in [
        "It costs $5 to $10.",
        "From $5-$10, or US$5 and US$6.",
        "Between $5 and $6 a month, $7/year.",
        "$1,000 or ($1,$2)?",
        "Set $HOME and $PATH, then $HOME/bin:$PATH.",
        "echo $a/$b, $i=$((i+1)) and $?",
        "kill $$ and wait $$",
        "PID $$ here",
        "Run `$x$` and `echo \\(a_1\\)`.",
        "```sh\necho $x$ $$y^2$$ \\[a=b\\]\n```",
        "    $x^2$ is indented code",
        r"A \$5 and \$6 price",
        r"Escaped \[note\] and \(see below\).",
        r"- \[x\] done",
        r"C:\(new)\[old]",
        "awk '{print $1+$NF}'",
        "No signs at all",
    ] {
        untouched(s);
    }
}

#[test]
fn formulas_are_found_in_prose() {
    let seen = |s: &str| lift(s, false).1.iter().map(|f| f.lines.clone().map_or(f.raw.clone(), |l| l.join("/"))).collect::<Vec<_>>();
    assert_eq!(seen("Where $x$ is $x^2 + 1$, and $n = 3$."), ["x", "x² + 1", "n = 3"]);
    assert_eq!(seen(r"Take \(a_1\) and \( b \)."), ["a₁", "b"]);
    assert_eq!(seen("It costs $5, so $x = 5$."), ["x = 5"]);
    assert_eq!(seen("Sum:\n$$ \\frac{18}{12} $$.\nDone"), ["18/12."]);
    assert_eq!(seen("> $$\n> a = b\n> $$"), ["a = b"]);
    assert_eq!(seen("\\begin{align*} a &= b \\\\ c &= d \\end{align*}"), ["a = b/c = d"]);
    assert_eq!(seen("It is $5 to make \\(x\\) for $3"), ["x"]);
    // code between two signs parts them
    assert_eq!(seen("$x = `a` + 1$"), Vec::<String>::new());
}

/// While a reply streams, LaTeX that hasn't ended never shows, and what shows only grows.
#[test]
fn a_growing_reply_never_shows_half_a_formula() {
    let whole = "First $x^2$ and \\(a_1\\), then:\n\n$$\n\\begin{aligned} a &= \\frac{1}{2} \\\\ b &= 4 \\end{aligned}\n$$\n\nCosts $5 to $10, ok. \\[ E = mc^2 \\]\nEnd.";
    let mut was = 0;
    for (n, _) in whole.char_indices().chain([(whole.len(), ' ')]) {
        let (out, f) = lift(&whole[..n], n < whole.len());
        let text = f.iter().enumerate().fold(out, |t, (i, f)| t.replace(&format!("{MARK}{i}{MARK_END}"), &f.lines.clone().unwrap_or(vec![f.raw.clone()]).join("\n")));
        assert!(!text.contains('\\') && !text.contains('^') && !text.contains("$x") && !text.contains("$$"), "at {n}: {text:?}");
        let len = text.split_whitespace().map(|w| w.chars().count()).sum::<usize>();
        assert!(len >= was, "at {n} it went back ({was}): {text:?}\n{:?}", &whole[..n]);
        was = len;
    }
    // a long derivation's finished lines show before it ends
    let (_, f) = lift("$$\\begin{aligned} a &= 1 \\\\ b &= \\frac{2", true);
    assert_eq!(f[0].lines, Some(vec!["a = 1".to_string()]));
    // a price or a variable isn't waited for
    assert_eq!(lift("It costs $5 to", true).0, "It costs $5 to");
    assert_eq!(lift("Set $HOME", true).0, "Set $HOME");
}
