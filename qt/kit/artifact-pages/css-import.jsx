import React, { useState, useEffect } from 'react';
import './App.css';
import { Plus } from 'lucide-react';

export default function App() {
  useEffect(() => { window.__lpReport("CHECK cssimport drew"); }, []);
  return <div className="p-4"><Plus size={20} /> Hello</div>;
}
