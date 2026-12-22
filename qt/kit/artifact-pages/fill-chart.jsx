import React, { useEffect } from "react";
import { LineChart, Line, XAxis, YAxis, ResponsiveContainer } from "recharts";
// (how it went: on the page, for a saved one in a browser, and in the log)
const check = (name, bad) => { const say = `CHECK ${name} ${bad.length ? "BAD " + bad.join(", ") : "ok"}`; document.getElementById("say").textContent = say; window.__lpReport(say); };
const page = () => document.documentElement;
const Say = () => <b id="say" style={{ position: "fixed", right: 8, bottom: 8, background: "#fff", color: "#000", font: "12px monospace" }} />;
const data = [3, 5, 2, 8, 6].map((v, i) => ({ day: "Day " + (i + 1), v }));
export default function App() {
  useEffect(() => {
    const look = (name) => {
      const h = document.querySelector("svg.recharts-surface").getBoundingClientRect().height, bad = [];
      if (Math.abs(h - innerHeight) > 80) bad.push(`chart ${h} of ${innerHeight}`);
      if (page().scrollHeight > innerHeight) bad.push("a scroll bar");
      check(name, bad);
    };
    setTimeout(() => { look("chart"); addEventListener("resize", () => setTimeout(() => look("chart resized"), 700)); }, 1200);
  }, []);
  return <div className="h-full flex flex-col bg-white"><h1 className="text-xl p-2">Sales</h1>
    <div className="flex-1 min-h-0"><ResponsiveContainer width="100%" height="100%"><LineChart data={data}><XAxis dataKey="day" /><YAxis /><Line dataKey="v" isAnimationActive={false} /></LineChart></ResponsiveContainer></div><Say /></div>;
}
