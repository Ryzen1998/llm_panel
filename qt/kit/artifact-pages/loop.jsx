import './App.css';
const { useState } = React;
function Row({ n }) { const [k] = useState(n); return <li className="border p-2">{k}</li>; }
const App = () => { const [n, setN] = useState(2); useEffect(() => { window.__lpReport("CHECK react shown " + document.querySelectorAll("li").length); }, []); return <ul className="bg-black bg-opacity-50">{[1, n].map(i => <Row key={i} n={i} />)}</ul>; };
