function Card({ user }) { return <p>{user}</p>; }
export default function App() { return <div><Card user={{ name: "Ana", age: 3 }} /></div>; }
