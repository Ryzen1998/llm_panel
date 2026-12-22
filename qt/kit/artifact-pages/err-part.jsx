import React from "react";
import { Canvas } from "@react-three/fiber";
import { OrbitControls, Reflector, type OrbitControlsProps } from "@react-three/drei";
import { AreaChart, Sparkline } from "recharts";

// Reflector isn't in drei any more; Sparkline never was in Recharts, and nothing here uses it
const Floor = (p: OrbitControlsProps) => <Reflector resolution={512} args={[10, 10]} />;

export default function App() {
  return <div style={{ height: "100%" }}><Floor /></div>;
}
