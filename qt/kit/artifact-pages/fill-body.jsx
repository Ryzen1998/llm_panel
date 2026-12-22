import React, { useEffect } from "react";
// (how it went: on the page, for a saved one in a browser, and in the log)
const check = (name, bad) => { const say = `CHECK ${name} ${bad.length ? "BAD " + bad.join(", ") : "ok"}`; document.getElementById("say").textContent = say; window.__lpReport(say); };
const page = () => document.documentElement;
const Say = () => <b id="say" style={{ position: "fixed", right: 8, bottom: 8, background: "#fff", color: "#000", font: "12px monospace" }} />;
// a drawing put into the body, beside the component: in view, not a window further down
export default function App() {
  useEffect(() => {
    const c = document.createElement("canvas"); c.width = 300; c.height = 200; c.style.background = "teal"; document.body.appendChild(c);
    setTimeout(() => check("body", c.getBoundingClientRect().bottom > innerHeight ? [`the drawing starts at ${c.getBoundingClientRect().top}`] : []), 500);
    return () => c.remove();
  }, []);
  return <><h1>A drawing below</h1><Say /></>;
}
