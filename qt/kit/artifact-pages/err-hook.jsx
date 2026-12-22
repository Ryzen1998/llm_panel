import { useState } from "react";
import * as THREE from "three";
import { motion, useMotionThing } from "framer-motion";

export default function App() {
  const [n] = useState(1);
  const x = useMotionThing(n);
  return <motion.div>{x}</motion.div>;
}
