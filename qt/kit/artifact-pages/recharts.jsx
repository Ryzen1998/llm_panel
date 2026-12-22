import React from 'react';
import { LineChart, Line, XAxis } from 'recharts';
const data = [{ x: 1, y: 2 }, { x: 2, y: 5 }];
export default function Dash() { return <LineChart width={300} height={200} data={data}><XAxis dataKey="x"/><Line dataKey="y"/></LineChart>; }
