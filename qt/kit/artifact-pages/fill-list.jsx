import React, { useEffect, useRef } from "react";
// (how it went: on the page, for a saved one in a browser, and in the log)
const check = (name, bad) => { const say = `CHECK ${name} ${bad.length ? "BAD " + bad.join(", ") : "ok"}`; document.getElementById("say").textContent = say; window.__lpReport(say); };
const page = () => document.documentElement;
const Say = () => <b id="say" style={{ position: "fixed", right: 8, bottom: 8, background: "#fff", color: "#000", font: "12px monospace" }} />;
// a chat: its list scrolls by itself, and the field under it stays in view
export default function App() {
  const [n, set] = React.useState(0), list = useRef(null);
  useEffect(() => { setTimeout(() => set(100), 300); setTimeout(() => {
    const bad = [], f = document.getElementById("field").getBoundingClientRect();
    if (Math.abs(f.bottom - innerHeight) > 1) bad.push(`the field ends at ${f.bottom} of ${innerHeight}`);
    if (page().scrollHeight > innerHeight) bad.push("the page scrolls too");
    if (list.current.scrollHeight <= list.current.clientHeight) bad.push("the list doesn't scroll");
    check("list", bad);
  }, 1000); }, []);
  return <div className="h-full flex flex-col bg-zinc-100"><div ref={list} className="flex-1 overflow-y-auto p-4">{Array.from({ length: n }, (_, i) => <p key={i} className="h-8">Message {i + 1}</p>)}</div>
    <input id="field" className="h-12 border bg-white px-3" placeholder="Write something" /><Say /></div>;
}
