import React, { useEffect } from "react";
import { Reflector, Float } from "@react-three/drei";
import { Gauge } from "recharts";
// asked for first, or never used: no fault
export default function App() {
  useEffect(() => { window.__lpReport("CHECK guard drew " + document.querySelectorAll("p").length); }, []);
  return <div>{Reflector ? <Reflector /> : <p>Without it</p>}</div>;
}
