import { useState } from "react";
function Counter() { const [n, set] = useState(0); set(n + 1); return <p>{n}</p>; }
export default function App() { return <Counter />; }
