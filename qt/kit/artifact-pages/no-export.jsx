const App = () => {
  const [items, setItems] = useState(["Milk"]);
  const [text, setText] = useState("");
  useEffect(() => { window.__lpReport && window.__lpReport("CHECK noexport drew " + document.querySelectorAll("li").length); }, []);
  return (
    <div className="max-w-md mx-auto p-6">
      <h1 className="text-2xl font-bold">Shopping list</h1>
      <input className="border p-2" value={text} onChange={e => setText(e.target.value)} />
      <button className="bg-blue-500 text-white px-3 py-2" onClick={() => setItems([...items, text])}>Add</button>
      <ul>{items.map(i => <li key={i}>{i}</li>)}</ul>
    </div>
  );
};
