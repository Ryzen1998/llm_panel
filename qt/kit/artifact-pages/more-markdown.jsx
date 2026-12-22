import React, { useState } from 'react';
import ReactMarkdown from 'react-markdown';
import remarkGfm from 'remark-gfm';
import remarkMath from 'remark-math';
import rehypeKatex from 'rehype-katex';
import 'katex/dist/katex.min.css';
import { Prism as SyntaxHighlighter } from 'react-syntax-highlighter';
import { oneDark } from 'react-syntax-highlighter/dist/esm/styles/prism';
const START = '# Title\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n- [x] done\n- [ ] open\n\nMass: $E = mc^2$\n\n$$\\int_0^1 x\\,dx$$\n\n```js\nconst a = 1; // hi\n```\n\n~~old~~';
export default function App() {
  const [md, setMd] = useState(START);
  React.useEffect(() => { setTimeout(() => { const q = s => document.querySelectorAll('#view ' + s).length; __lpReport(`CHECK reactmd table ${q('td')} tasks ${q('input')} math ${q('.katex')} hl ${q('.hljs-keyword')} del ${q('del')}`); }, 1000); }, []);
  return <div className="grid grid-cols-2 gap-4 p-4 h-screen"><div><input type="file" accept=".md" onChange={async e => setMd(await e.target.files[0].text())} /><textarea className="w-full h-5/6 border p-2 font-mono text-sm" value={md} onChange={e => setMd(e.target.value)} /></div>
    <div id="view" className="prose overflow-auto"><ReactMarkdown remarkPlugins={[remarkGfm, remarkMath]} rehypePlugins={[rehypeKatex]} components={{ code({ inline, className, children, ...p }) { const m = /language-(\w+)/.exec(className || ''); return m ? <SyntaxHighlighter style={oneDark} language={m[1]} PreTag="div" {...p}>{String(children).replace(/\n$/, '')}</SyntaxHighlighter> : <code className={className} {...p}>{children}</code>; } }}>{md}</ReactMarkdown></div></div>;
}
