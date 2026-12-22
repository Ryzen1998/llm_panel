// react-syntax-highlighter's component over the page's highlight.js; a style's name says dark or light.
import * as React from "react";
const DARK = { bg: "#1e1e2e", fg: "#cdd6f4", keyword: "#cba6f7", string: "#a6e3a1", number: "#fab387", comment: "#7f849c", title: "#89b4fa", type: "#f9e2af", attr: "#89dceb" };
const LIGHT = { bg: "#f6f8fa", fg: "#24292f", keyword: "#cf222e", string: "#0a3069", number: "#0550ae", comment: "#6e7781", title: "#8250df", type: "#953800", attr: "#0550ae" };
const css = (c, id) => `.${id} .hljs-keyword,.${id} .hljs-meta,.${id} .hljs-selector-tag,.${id} .hljs-name{color:${c.keyword}}.${id} .hljs-string,.${id} .hljs-regexp{color:${c.string}}
.${id} .hljs-number,.${id} .hljs-literal{color:${c.number}}.${id} .hljs-comment{color:${c.comment}}.${id} .hljs-title{color:${c.title}}.${id} .hljs-type,.${id} .hljs-built_in{color:${c.type}}.${id} .hljs-attr,.${id} .hljs-variable,.${id} .hljs-property{color:${c.attr}}`;
export function Prism({ children, language, style, customStyle, showLineNumbers, startingLineNumber = 1, wrapLongLines, PreTag = "pre", className = "", codeTagProps = {} }) {
  const code = String(Array.isArray(children) ? children.join("") : children ?? "").replace(/\n$/, "");
  const light = /light|^vs$|^prism$|ghcolors|github$|docco|default/i.test(String(style && style.lpName || "dark")), c = light ? LIGHT : DARK, id = light ? "lp-code-l" : "lp-code-d";
  const known = language && hljs.getLanguage(language);
  const html = React.useMemo(() => (known ? hljs.highlight(code, { language, ignoreIllegals: true }) : hljs.highlightAuto(code)).value, [code, language]);
  return <PreTag className={`${id} ${className}`} style={{ background: c.bg, color: c.fg, padding: "1em", margin: "0.5em 0", borderRadius: 6, overflow: "auto", font: "13px/1.5 ui-monospace, monospace", whiteSpace: wrapLongLines ? "pre-wrap" : "pre", display: "flex", ...customStyle }}>
    <style>{css(c, id)}</style>
    {showLineNumbers && <span aria-hidden="true" style={{ opacity: 0.5, textAlign: "right", paddingRight: "1em", userSelect: "none" }}>{code.split("\n").map((_, i) => i + startingLineNumber).join("\n")}</span>}
    <code {...codeTagProps} style={{ flex: 1, ...codeTagProps.style }} dangerouslySetInnerHTML={{ __html: html }} />
  </PreTag>;
}
Prism.registerLanguage = () => {};
export const Light = Prism, PrismLight = Prism, PrismAsync = Prism, LightAsync = Prism, PrismAsyncLight = Prism;
// `import { oneDark } from "react-syntax-highlighter/dist/esm/styles/prism"`: any name
export const styles = new Proxy({}, { get: (_, k) => k === "__esModule" ? true : k === "default" ? styles : { lpName: String(k) }, has: () => true });
export default Prism;
