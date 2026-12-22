import React, { useEffect } from "react";
// (how it went: on the page, for a saved one in a browser, and in the log)
const check = (name, bad) => { const say = `CHECK ${name} ${bad.length ? "BAD " + bad.join(", ") : "ok"}`; document.getElementById("say").textContent = say; window.__lpReport(say); };
const page = () => document.documentElement;
const Say = () => <b id="say" style={{ position: "fixed", right: 8, bottom: 8, background: "#fff", color: "#000", font: "12px monospace" }} />;
export default function App() {
  useEffect(() => { setTimeout(() => {
    const box = document.getElementById("box").getBoundingClientRect(), bad = [];
    if (Math.abs(box.height - innerHeight) > 1) bad.push(`height ${box.height} of ${innerHeight}`);
    if (page().scrollHeight > innerHeight) bad.push("a scroll bar");
    if (box.width !== innerWidth) bad.push(`width ${box.width}`);
    check("full", bad);
  }, 500); }, []);
  return <div id="box" style={{ height: "100%", background: "teal", color: "white" }}>Teal to the end<Say /></div>;
}
