import React, { useEffect, useRef } from "react";
// (how it went: on the page, for a saved one in a browser, and in the log)
const check = (name, bad) => { const say = `CHECK ${name} ${bad.length ? "BAD " + bad.join(", ") : "ok"}`; document.getElementById("say").textContent = say; window.__lpReport(say); };
const page = () => document.documentElement;
const Say = () => <b id="say" style={{ position: "fixed", right: 8, bottom: 8, background: "#fff", color: "#000", font: "12px monospace" }} />;
// a scene drawn to the size of its place, under a head, with its canvas in the line (so a little higher than its place)
export default function App() {
  const place = useRef(null), canvas = useRef(null);
  useEffect(() => {
    const fit = () => {
      const c = canvas.current, w = place.current.clientWidth, h = place.current.clientHeight;
      c.width = w; c.height = h; c.style.width = w + "px"; c.style.height = h + "px";
      const g = c.getContext("2d"); g.fillStyle = "#0b1020"; g.fillRect(0, 0, w, h);
      g.fillStyle = "#e8a13a"; g.beginPath(); g.arc(w / 2, h / 2, h / 4, 0, 7); g.fill();
    };
    const o = new ResizeObserver(fit); o.observe(place.current); fit();
    let first;
    setTimeout(() => { first = canvas.current.clientHeight; }, 500);
    setTimeout(() => {
      const bad = [], h = canvas.current.clientHeight;
      if (h < innerHeight - 100 || h > innerHeight) bad.push(`scene ${h} of ${innerHeight}`);
      if (h !== first) bad.push(`it grows: ${first}, ${h}`);
      check("scene", bad);
      addEventListener("resize", () => setTimeout(() => { const h = canvas.current.clientHeight; check("scene resized", h > innerHeight || h < innerHeight - 100 ? [`scene ${h} of ${innerHeight}`] : []); }, 500));
    }, 1500);
  }, []);
  return <div style={{ height: "100%", background: "#123" }}><div ref={place} style={{ width: "100%", height: "100%" }}><canvas ref={canvas} /></div><Say /></div>;
}
