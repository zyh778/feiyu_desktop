/** 验证真实 Markdown 解析、数学排版和模型输出边界。 */
import test from 'node:test';
import assert from 'node:assert/strict';
import { renderMarkdown } from './assistant-markdown.mjs';

test('标题、表格、嵌套列表、强调和链接按 Markdown 渲染', () => {
  const html = renderMarkdown('## 标题\n\n**重点** 与 ~~删除~~\n\n- 第一项\n  - 子项\n\n| 名称 | 值 |\n| --- | --- |\n| A | 1 |\n\n[文档](https://example.com)');
  assert.match(html, /<h2>标题<\/h2>/);
  assert.match(html, /<strong>重点<\/strong>/);
  assert.match(html, /<s>删除<\/s>/);
  assert.match(html, /<li>第一项\s*<ul>\s*<li>子项/);
  assert.match(html, /<table>[\s\S]*<td>A<\/td>/);
  assert.match(html, /href="https:\/\/example.com" target="_blank" rel="noopener noreferrer"/);
});

test('美元符号与 LaTeX 括号的行内、块级公式都能排版', () => {
  const html = renderMarkdown(String.raw`行内 $E=mc^2$ 和 \(a^2+b^2=c^2\)。

$$
\frac{1}{2}
$$

\[
\int_0^1 x^2\,dx
\]`);
  assert.equal((html.match(/class="katex"/g) || []).length, 4);
  assert.equal((html.match(/class="katex-display"/g) || []).length, 2);
  assert.match(html, /<math /);
});

test('每个代码块都有复制入口，代码高亮不会把代码中的公式或 HTML 当正文解析', () => {
  const html = renderMarkdown('```javascript\nconst value = "$x$ <tag>";\nconsole.log(value);\n```\n\n    plain <code>\n');
  assert.equal((html.match(/class="code-copy"/g) || []).length, 2);
  assert.match(html, /hljs-keyword/);
  assert.match(html, /&lt;tag&gt;/);
  assert.doesNotMatch(html, /class="katex"|<tag>|<code>plain/);
});

test('未闭合代码和公式在流式输入中不会阻断渲染', () => {
  for (const text of ['```python\nprint("你好")', '$$\n\\frac{', String.raw`\[\sqrt{`, '$a^', '```unknown\n<b>&test']) {
    const html = renderMarkdown(text);
    assert.equal(typeof html, 'string');
    assert.ok(html.length > 0);
  }
  assert.match(renderMarkdown('```unknown\n<b>&test'), /&lt;b&gt;&amp;test/);
});

test('模型 HTML、危险链接、恶意语言标记和公式命令不能生成执行入口', () => {
  const html = renderMarkdown([
    '<script>alert(1)</script>', '<img src=x onerror=alert(1)>', '[点击](javascript:alert(1))',
    '```js" onclick="alert(1)', '<img src=x onerror=alert(1)>', '```',
    String.raw`$\href{javascript:alert(1)}{bad}$`,
    String.raw`$\htmlClass{evil}{x}$`,
  ].join('\n\n'));
  assert.doesNotMatch(html, /<script|<img|onclick="|href="javascript:|class="evil"/);
});

test('正文同行中的 $$...$$ 块级公式也会规范排版，且不破坏代码块或行内代码', () => {
  const html = renderMarkdown('显存估算：$$M = W \\times H \\times 4$$\n\n`$$raw$$`\n\n```\n公式：$$not_math$$\n```');
  assert.equal((html.match(/class="katex-display"/g) || []).length, 1);
  assert.match(html, /<code>\$\$raw\$\$<\/code>/);
  assert.match(html, /not_math/);
});

test('公式解析错误显示可读内容，普通货币和行内代码保留原样', () => {
  const html = renderMarkdown('价格 $20 与 $30，代码 `$x$`。\n\n$\\unknowncommand{x}$');
  assert.match(html, /\$20 与 \$30/);
  assert.match(html, /<code>\$x\$<\/code>/);
  assert.ok(html.includes('unknowncommand'));
});
