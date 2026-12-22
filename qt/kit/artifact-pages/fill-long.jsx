import React, { useEffect } from "react";
// (how it went: on the page, for a saved one in a browser, and in the log)
const check = (name, bad) => { const say = `CHECK ${name} ${bad.length ? "BAD " + bad.join(", ") : "ok"}`; document.getElementById("say").textContent = say; window.__lpReport(say); };
const page = () => document.documentElement;
const Say = () => <b id="say" style={{ position: "fixed", right: 8, bottom: 8, background: "#fff", color: "#000", font: "12px monospace" }} />;
// 100 % high and much longer than the window: its colours go all the way, the head stays, one scroll bar
export default function App() {
  useEffect(() => { setTimeout(() => {
    const box = document.getElementById("box"), bad = [], all = page().scrollHeight;
    if (all < 3000) bad.push(`only ${all} long`);
    if (Math.abs(box.getBoundingClientRect().height + 40 - all) > 1) bad.push(`colour to ${box.getBoundingClientRect().height + 40} of ${all}`);
    scrollTo(0, 1e6);
    if (Math.abs(scrollY - (all - page().clientHeight)) > 1) bad.push(`scrolled to ${scrollY}`);
    if (Math.abs(document.getElementById("head").getBoundingClientRect().top) > 1) bad.push("the head went");
    if (document.getElementById("end").getBoundingClientRect().bottom > innerHeight) bad.push("the end is cut off");
    if ([...document.querySelectorAll("#root *, #root, body")].some((e) => /auto|scroll/.test(getComputedStyle(e).overflowY))) bad.push("a second scroll bar");
    check("long", bad);
  }, 500); }, []);
  return <>
    <header id="head" style={{ position: "sticky", top: 0, height: 40, background: "#222", color: "#fff" }}>Head</header>
    <div id="box" style={{ height: "100%", background: "linear-gradient(#0f766e, #7c2d12)", color: "white" }}>
      {Array.from({ length: 80 }, (_, i) => <p key={i} style={{ height: 40, margin: 0 }}>Line {i + 1}</p>)}
      <p id="end" style={{ margin: 0 }}>The end</p><Say />
    </div>
  </>;
}
