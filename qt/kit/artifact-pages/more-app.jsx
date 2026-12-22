import React from 'react';
import { motion, AnimatePresence } from 'framer-motion';
import { create } from 'zustand';
import { persist } from 'zustand/middleware';
import { BrowserRouter as Router, Routes, Route, Link, useParams } from 'react-router-dom';
import { format, addDays } from 'date-fns';
import { de } from 'date-fns/locale';
import dayjs from 'dayjs';
import relativeTime from 'dayjs/plugin/relativeTime';
import _ from 'lodash';
import debounce from 'lodash/debounce';
import { v4 as uuidv4 } from 'uuid';
import confetti from 'canvas-confetti';
import { Line } from 'react-chartjs-2';
import { Chart as ChartJS, registerables } from 'chart.js';
import QRCode from 'qrcode';
import { twMerge } from 'tailwind-merge';
import * as XLSX from 'xlsx';
import { saveAs } from 'file-saver';
import { jsPDF } from 'jspdf';
ChartJS.register(...registerables); dayjs.extend(relativeTime);
const useStore = create(persist((set) => ({ n: 1, inc: () => set((s) => ({ n: s.n + 1 })) }), { name: 'store' }));
function Item() { const { id } = useParams(); return <p id="item">Item {id}</p>; }
function Home() { const { n, inc } = useStore(); const [qr, setQr] = React.useState(''); React.useEffect(() => { QRCode.toDataURL('hi').then(setQr); }, []);
  return <motion.div initial={{ x: -50 }} animate={{ x: 0 }} className={twMerge('p-2', 'p-6 space-y-4')}><h1 className="text-2xl">Home</h1><button id="inc" className="rounded bg-blue-600 px-3 py-1 text-white" onClick={inc}>n {n}</button><p id="date">{format(addDays(new Date(2026, 2, 1), 1), 'd. MMMM', { locale: de })}, {dayjs().fromNow()}</p>{qr && <img id="qr" src={qr} />}
    <div style={{ width: 420 }}><Line data={{ labels: ['a', 'b', 'c'], datasets: [{ label: 'Sales', data: [1, 4, 2], borderColor: 'teal' }] }} /></div></motion.div>; }
export default function App() {
  React.useEffect(() => { setTimeout(() => document.querySelector('#inc').click(), 500); setTimeout(() => { const s = [document.querySelector('#inc').textContent, document.querySelector('#date').textContent, 'qr ' + !!document.querySelector('#qr'), 'chart ' + !!document.querySelector('canvas'), _.sum([1, 2]), typeof debounce, uuidv4().length, typeof confetti, typeof XLSX.read, typeof saveAs, typeof jsPDF]; window.__s = s; document.querySelector('#go').click(); }, 1000); setTimeout(() => __lpReport('CHECK app ' + window.__s.join(' ') + ' ' + document.querySelector('#item')?.textContent), 1400); setTimeout(() => document.querySelector('#home').click(), 1600); }, []);
  return <Router><nav className="flex gap-4 border-b p-3"><Link id="home" to="/">Home</Link><Link id="go" to="/item/7">Item</Link></nav><AnimatePresence><Routes><Route path="/" element={<Home />} /><Route path="/item/:id" element={<Item />} /></Routes></AnimatePresence></Router>;
}
