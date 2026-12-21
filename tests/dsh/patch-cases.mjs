// Odd patches and what dsh's own parser makes of each: the files it would change, or null where it
// refuses the patch. `guard.rs`'s tests hold `patch_files` to them.
//   node tests/dsh/patch-cases.mjs [HOW_MANY [SEED]] > tests/dsh/patch-cases.json
import { pathToFileURL } from 'node:url'
import { homedir } from 'node:os'
const dsh = process.env.DSH_DIR ?? `${homedir()}/local-llm/dsh`
const { parsePatch } = await import(pathToFileURL(`${dsh}/node_modules/@deepseek-ai/dsh-fs-patch/lib/index.js`))

const B = '*** Begin Patch', E = '*** End Patch', A = '*** Add File: ', D = '*** Delete File: ', U = '*** Update File: ', M = '*** Move to: '
const wrap = (...l) => [B, ...l, E].join('\n')
const cases = [
  wrap(), '', ' \n', B, E, `${B}\n${E}\n\n`, `x\n${wrap()}`, wrap(`${A}a`, '+x'), wrap(` ${A}/etc/x`, '+x'), wrap(`\t${U}/etc/x`, '@@', '+x'),
  wrap(`${U}a`, '@@', ' x', `${M}/etc/x`), wrap(`${U}a`, `${M}/etc/x`, '@@', '+x'), wrap(`${U}a`, ` ${M}/etc/x`, '@@', '+x'), wrap(`${U}a`, `${M}b`, `${M}/etc/x`, '+x'),
  wrap(`${U}a`, '@@', '+x', ` ${A}/etc/x`), wrap(`${U}a`, '@@', '+x', ` ${E}`, `${A}/etc/x`), wrap(`${A}a`, '+x', ` ${U}/etc/x`, '-a', '+b'),
  wrap(`${A} /etc/x`, '+x'), wrap(`${A}/etc/x \u00a0`, '+x'), wrap(`\u3000${A}/etc/x`, '+x'), wrap(`\ufeff${A}/etc/x`, '+x'), `\ufeff${wrap(`${A}/etc/x`)}`, wrap(`\u200b${A}/etc/x`),
  wrap(`${A}/etc/x`, '+x').replaceAll('\n', '\r\n'), wrap(`${A}/etc/x`, '+x').replaceAll('\n', '\r\r\n'), wrap(`${A}a\r${A}/etc/x`, '+x'), wrap(`${A}a\u2028${A}/etc/x`), wrap(`${A}a\v${A}/etc/x`), wrap(`${A}a\u0085`),
  `<<EOF\n${wrap(`${A}/etc/x`)}\nEOF`, `<<'EOF'\n${wrap(`${A}/etc/x`)}\n  EOF`, `<<"EOF"\n${wrap(`${A}/etc/x`)}\nxEOF`, `<<EOF\n${B}\n${E}`, `<<EOF\n${B}\nEOF`, `<<EOF \n${wrap()}\nEOF`,
  wrap(`${U}a`), wrap(`${U}a`, '@@'), wrap(`${U}a`, '@@', '@@', '+x'), wrap(`${U}a`, '', `${D}/etc/x`), wrap(`${U}a`, '+x', '*** End of File', '', `${D}/etc/x`), wrap(`${U}a`, '+x', '*** End of File', '+y'),
  wrap(`${U}a`, '*** End of File', '+y'), wrap(`${U}a`, '*** End of File', `${M}/etc/x`, '+y'), wrap(E, `${A}/etc/x`), wrap(E, ''), wrap(`${A}a`, 'x'), wrap(`${D}a`, '+x'), wrap('*** Environment ID: x', `${A}a`), wrap(A, '+x'), wrap(A.trimEnd()), wrap(`*** add file: a`), wrap(`***  Add File: a`),
  wrap(`${A}~/x`), wrap(`${A}a`, '+x', `+${A}/etc/x`),
]
// and lines put together at random (the same ones for a seed)
let seed = Number(process.argv[3] ?? 7)
const rnd = n => { seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff; return (seed >> 8) % n }
const pick = a => a[rnd(a.length)]
const line = () => pick(['', '', ' ', '\t', '\u00a0', '  ']) + pick([A, D, U, U, M, '@@', '@@ f', '+', '-', ' ', '', '+x', '-y', ' z', '*** End of File', E, B, 'junk', '*** ', '<<EOF', 'EOF'])
  + pick(['', '', '', 'a', '/etc/x', 'b c', '~/q']) + pick(['', '', '', ' ', '\r', '\t', '\ufeff'])
const want = Number(process.argv[2] ?? 400)
while (cases.length < want) {
  const body = Array.from({ length: rnd(7) }, line)
  if (rnd(3)) body.unshift(pick([U, U, A, D]) + pick(['a', '/etc/x']))
  let p = wrap(...body)
  if (rnd(6) === 0) p = `${pick(['<<EOF', "<<'EOF'", '<<"EOF"', ' <<EOF'])}\n${p}\n${pick(['EOF', ' EOF', 'E'])}`
  if (rnd(8) === 0) p = p.replaceAll('\n', '\r\n')
  if (rnd(8) === 0) p = `\n ${p} \n`
  cases.push(p)
}
const rows = cases.map(patch => {
  try {
    return [patch, parsePatch(patch).flatMap(o => o.moveTo === undefined ? [o.path] : [o.path, o.moveTo])]
  } catch { return [patch, null] }
})
console.log('[\n' + rows.map(r => JSON.stringify(r)).join(',\n') + '\n]')
