import React, { useEffect } from "react";
// (how it went: on the page, for a saved one in a browser, and in the log)
const check = (name, bad) => { const say = `CHECK ${name} ${bad.length ? "BAD " + bad.join(", ") : "ok"}`; document.getElementById("say").textContent = say; window.__lpReport(say); };
const page = () => document.documentElement;
const Say = () => <b id="say" style={{ position: "fixed", right: 8, bottom: 8, background: "#fff", color: "#000", font: "12px monospace" }} />;
// Tailwind's names: h-full in h-full, then min-h-screen in place of it
export default function App() {
  const [screen, set] = React.useState(false);
  useEffect(() => { setTimeout(() => {
    const bad = [], h = (id) => document.getElementById(id).getBoundingClientRect().height;
    if (Math.abs(h("inner") - innerHeight) > 1) bad.push(`h-full ${h("inner")} of ${innerHeight}`);
    set(true);
    setTimeout(() => {
      if (Math.abs(h("outer") - innerHeight) > 1) bad.push(`min-h-screen ${h("outer")} of ${innerHeight}`);
      if (page().scrollHeight > innerHeight) bad.push("a scroll bar");
      check("tail", bad);
    }, 400);
  }, 500); }, []);
  return <div id="outer" className={(screen ? "min-h-screen" : "h-full") + " bg-slate-900 text-white"}>
    <div id="inner" className="h-full flex items-center justify-center bg-gradient-to-br from-indigo-600 to-rose-500 p-4">In the middle</div><Say />
  </div>;
}
