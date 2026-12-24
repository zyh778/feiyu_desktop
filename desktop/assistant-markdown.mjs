/** 快捷问答的本地 Markdown 渲染：公式、代码高亮与复制入口共用同一实现。 */
import MarkdownIt from 'markdown-it';
import { katex } from '@mdit/plugin-katex';
import hljs from 'highlight.js/lib/common';

const markdown = new MarkdownIt({ html: false, breaks: true });
markdown.use(katex, { delimiters: 'all', throwOnError: false, trust: false, maxExpand: 1000, maxSize: 20 });
// 模型正文只显示文本和本地排版，不因 Markdown 图片语法发起额外网络请求。
markdown.disable('image');

/** 渲染围栏及缩进代码块；剪贴板从 code 节点取原文，不带高亮标签和工具栏。 */
function codeBlock(tokens, index) {
  const token = tokens[index];
  const info = (token.info || '').trim().split(/\s+/)[0];
  const language = /^[\w+-]{1,40}$/.test(info) ? info : '';
  const escaped = markdown.utils.escapeHtml;
  let code = escaped(token.content);
  // 超长代码仅展示原文，避免流式增量中反复进行耗时的语法分析。
  if (language && hljs.getLanguage(language) && token.content.length < 100000) {
    code = hljs.highlight(token.content, { language, ignoreIllegals: true }).value;
  }
  return '<section class="code-block"><div class="code-toolbar"><span>' + escaped(language || '代码')
    + '</span><button type="button" class="code-copy" aria-label="复制代码">复制代码</button></div>'
    + '<pre><code class="hljs' + (language ? ' language-' + escaped(language) : '') + '">' + code + '</code></pre></section>\n';
}
markdown.renderer.rules.fence = codeBlock;
markdown.renderer.rules.code_block = codeBlock;

/** 外部链接使用独立浏览器入口；Markdown 自带协议校验，不接受可执行链接。 */
markdown.renderer.rules.link_open = (tokens, index, options, _env, renderer) => {
  tokens[index].attrSet('target', '_blank');
  tokens[index].attrSet('rel', 'noopener noreferrer');
  return renderer.renderToken(tokens, index, options);
};

/** 规范化正文中的同行块级公式（如“公式：$$x^2$$”），避免 KaTeX 插件仅识别独占行而原样输出美元符。 */
function normalizeInlineDisplayMath(source) {
  const parts = String(source).split(/(```[\s\S]*?(?:```|$)|~~~[\s\S]*?(?:~~~|$)|`[^`\n]*`)/g);
  return parts
    .map((part, idx) => {
      if (idx % 2 === 1) return part;
      return part.replace(/([^\n\s$])([ \t]*\$\$[^\n$]+?\$\$)/g, '$1\n\n$2').replace(/(\$\$[^\n$]+?\$\$)[ \t]*([^\n\s$])/g, '$1\n\n$2');
    })
    .join('');
}

/** 容忍流式回答中尚未闭合的公式或围栏，后续内容到达时重新解析即可。 */
export function renderMarkdown(text) {
  return markdown.render(normalizeInlineDisplayMath(text));
}

const copyTimers = new WeakMap();

/** 两类复制按钮都提供结果反馈；复制的始终是原始文本，不含排版和按钮文字。 */
export async function copyText(button, text) {
  const label = button.dataset.copyLabel || button.textContent;
  button.dataset.copyLabel = label;
  clearTimeout(copyTimers.get(button));
  try {
    await navigator.clipboard.writeText(text);
    button.textContent = '已复制';
  } catch {
    button.textContent = '复制失败';
  }
  copyTimers.set(button, setTimeout(() => { button.textContent = label; }, 1600));
}

/** 事件委托保留在记录容器上，流式更新重建代码节点后复制仍然可用。 */
export function bindCodeCopy(container) {
  container.addEventListener('click', event => {
    const button = event.target.closest('.code-copy');
    if (!button || !container.contains(button)) return;
    const code = button.closest('.code-block')?.querySelector('pre code');
    if (code) void copyText(button, code.textContent);
  });
}
