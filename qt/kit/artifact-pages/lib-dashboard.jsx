import React, { useState } from "react";
import { LineChart, Line, BarChart, Bar, PieChart, Pie, Cell, XAxis, YAxis, CartesianGrid, Tooltip, Legend, ResponsiveContainer } from "recharts";
import { TrendingUp, Users, DollarSign, Github, SparklyUnicorn } from "lucide-react";

const sales = [{ month: "Jan", sales: 4000, cost: 2400 }, { month: "Feb", sales: 3000, cost: 1398 }, { month: "Mar", sales: 5200, cost: 2800 }, { month: "Apr", sales: 4780, cost: 3908 }];
const COLORS = ["#6366f1", "#22c55e", "#f59e0b"];
const Card = ({ icon: Icon, label, value }) => (
  <div className="bg-white rounded-xl shadow p-4 flex items-center gap-3"><Icon className="w-6 h-6 text-indigo-500" /><div><p className="text-sm text-gray-500">{label}</p><p className="text-xl font-bold">{value}</p></div></div>
);
export default function Dashboard() {
  const [tab, setTab] = useState("line");
  React.useEffect(() => { setTimeout(() => window.__lpReport("CHECK dash lines " + document.querySelectorAll(".recharts-line-curve").length + " bars " + document.querySelectorAll(".recharts-bar-rectangle").length + " slices " + document.querySelectorAll(".recharts-pie-sector").length + " icons " + document.querySelectorAll("svg.lucide").length + " of " + document.querySelectorAll(".shadow > svg").length), 2200); }, []);
  return (
    <div className="min-h-screen bg-gray-100 p-6 space-y-4">
      <h1 className="text-2xl font-bold flex gap-2 items-center"><Github size={22} /> Sales <SparklyUnicorn size={18} /></h1>
      <div className="grid grid-cols-3 gap-4"><Card icon={DollarSign} label="Revenue" value="$16,980" /><Card icon={Users} label="Customers" value="1,204" /><Card icon={TrendingUp} label="Growth" value="+12%" /></div>
      <div className="bg-white rounded-xl shadow p-4"><ResponsiveContainer width="100%" height={220}><LineChart data={sales}><CartesianGrid strokeDasharray="3 3" /><XAxis dataKey="month" /><YAxis /><Tooltip /><Legend /><Line type="monotone" dataKey="sales" stroke="#6366f1" /><Line type="monotone" dataKey="cost" stroke="#22c55e" /></LineChart></ResponsiveContainer></div>
      <div className="grid grid-cols-2 gap-4">
        <div className="bg-white rounded-xl shadow p-4"><ResponsiveContainer width="100%" height={180}><BarChart data={sales}><XAxis dataKey="month" /><Bar dataKey="sales" fill="#6366f1" /></BarChart></ResponsiveContainer></div>
        <div className="bg-white rounded-xl shadow p-4"><ResponsiveContainer width="100%" height={180}><PieChart><Pie data={sales.slice(0, 3)} dataKey="sales" nameKey="month" outerRadius={70}>{sales.slice(0, 3).map((e, i) => <Cell key={i} fill={COLORS[i]} />)}</Pie></PieChart></ResponsiveContainer></div>
      </div>
    </div>
  );
}
