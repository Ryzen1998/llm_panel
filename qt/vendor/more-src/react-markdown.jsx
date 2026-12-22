// react-markdown with the plugins pages put beside it. Code colours come from the page's highlight.js.
import Markdown, { defaultUrlTransform } from "react-markdown";
import remarkGfm from "remark-gfm";
import remarkMath from "remark-math";
import rehypeKatex from "rehype-katex";
import { fromHtmlIsomorphic } from "hast-util-from-html-isomorphic";
import { visit } from "unist-util-visit";
const words = n => n.type === "text" ? n.value : (n.children || []).map(words).join("");
const rehypeHighlight = () => tree => visit(tree, "element", (n, i, parent) => {
  if (n.tagName !== "code" || !parent || parent.tagName !== "pre" || !globalThis.hljs) return;
  const name = ((n.properties.className || []).find(c => /^language-/.test(c)) || "").slice(9);
  if (!name || !hljs.getLanguage(name)) return;
  n.properties.className = [...n.properties.className, "hljs"];
  n.children = fromHtmlIsomorphic(hljs.highlight(words(n), { language: name, ignoreIllegals: true }).value, { fragment: true }).children;
});
// HTML in the document: each piece as it stands
const rehypeRaw = () => tree => visit(tree, "raw", (n, i, parent) => {
  const made = fromHtmlIsomorphic(n.value, { fragment: true }).children;
  parent.children.splice(i, 1, ...made);
  return i + made.length;
});
export { Markdown, defaultUrlTransform, remarkGfm, remarkMath, rehypeKatex, rehypeHighlight, rehypeRaw };
export default Markdown;
