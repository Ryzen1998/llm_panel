import React, { useEffect } from "react";
// (how it went: on the page, for a saved one in a browser, and in the log)
const check = (name, bad) => { const say = `CHECK ${name} ${bad.length ? "BAD " + bad.join(", ") : "ok"}`; document.getElementById("say").textContent = say; window.__lpReport(say); };
const page = () => document.documentElement;
const Say = () => <b id="say" style={{ position: "fixed", right: 8, bottom: 8, background: "#fff", color: "#000", font: "12px monospace" }} />;
// a page with no height of its own, as the template of Vite styles it: as wide as it was, no longer than its words
export default function App() {
  const [n, set] = React.useState(3);
  useEffect(() => { setTimeout(() => {
    const bad = [], root = document.getElementById("root").getBoundingClientRect();
    if (page().scrollHeight > page().clientHeight || page().scrollWidth > innerWidth) bad.push("a scroll bar");
    if (Math.abs(root.width - Math.min(600, innerWidth)) > 1 || Math.abs(root.left - (innerWidth - root.width) / 2) > 1) bad.push(`width ${root.width} at ${root.left}`);
    set(200);
    setTimeout(() => {
      if (page().scrollHeight < 200 * 30) bad.push(`only ${page().scrollHeight} long`);
      set(3);
      setTimeout(() => { if (page().scrollHeight > page().clientHeight) bad.push("it stayed long"); check("plain", bad); }, 400);
    }, 400);
  }, 500); }, []);
  return <><style>{"#root { max-width: 600px; margin: 0 auto; padding: 2rem; text-align: center; }"}</style>
    <h1>Plain</h1>{Array.from({ length: n }, (_, i) => <p key={i} style={{ height: 30, margin: 0 }}>Line {i + 1}</p>)}<button>Button</button><Say /></>;
}
