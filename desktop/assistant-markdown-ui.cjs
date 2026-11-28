/** 在真实问答页面检查公式、代码、表格与两类复制按钮，不改写系统剪贴板。 */
const assert = require('node:assert/strict');
const { writeFileSync } = require('node:fs');
const { nativeTheme } = require('electron');

/** 使用现有流式测试夹具逐段送达 Markdown，并从可见按钮触发复制。 */
module.exports = async function checkAssistantMarkdown(window, { ask, event, until, evaluate }) {
  const code = 'const greeting = "你好 <世界>";\nconsole.log(greeting);\n';
  const answer = [
    '## 公式与代码', '',
    '行内公式：$E=mc^2$，以及 \\(a^2+b^2=c^2\\)。', '',
    '$$', '\\frac{-b \\pm \\sqrt{b^2-4ac}}{2a}', '$$', '',
    '\\[', '\\int_0^1 x^2\\,dx=\\frac{1}{3}', '\\]', '',
    '```javascript', code.trimEnd(), '```', '',
    '| 项目 | 说明 |', '| --- | --- |', '| 公式 | 本地渲染 |', '',
    '- 一级项目', '  - 二级项目', '',
    '[文档](https://example.com/docs)', '',
    '<img src=x onerror=alert(1)>',
  ].join('\n');
  const originalSize = window.getSize();
  const originalTheme = nativeTheme.themeSource;
  await evaluate(`(() => {
    const previous = Object.getOwnPropertyDescriptor(navigator, 'clipboard');
    window.__markdownCopies = [];
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: {
      async writeText(text) { window.__markdownCopies.push(text); }
    }});
    window.__restoreMarkdownClipboard = () => {
      if (previous) Object.defineProperty(navigator, 'clipboard', previous);
      else delete navigator.clipboard;
    };
    return true;
  })()`);
  try {
    // 新问答仍在生成时就应该出现公式和代码复制，未闭合的代码块也可预览。
    await ask('请用 Markdown 展示公式、代码和表格');
    await until('busy', 'Markdown 问答没有开始');
    const prefix = answer.indexOf('```javascript');
    await event('delta', { text: answer.slice(0, prefix) + '```javascript\n' + code });
    await until('turns.at(-1).replyNode.querySelectorAll(".katex").length===4', '行内或块级公式未渲染');
    await until('turns.at(-1).replyNode.querySelector(".code-copy")!==null', '代码块缺少复制按钮');
    assert.equal(await evaluate('turns.at(-1).replyNode.querySelector("pre code").textContent'), code);
    assert.ok(await evaluate('turns.at(-1).replyNode.querySelectorAll(".hljs-keyword,.hljs-string").length>0'));
    await evaluate('turns.at(-1).replyNode.querySelector(".code-copy").click();true');
    await until('window.__markdownCopies.length===1', '代码复制没有调用剪贴板');
    assert.equal(await evaluate('window.__markdownCopies[0]'), code);

    // 后续增量替换了代码节点，事件委托仍须支持复制，不把格式标签和语言名称带入剪贴板。
    const supplied = answer.slice(0, prefix) + '```javascript\n' + code;
    await event('delta', { text: answer.slice(supplied.length) });
    await evaluate('window.__streamTest.finish();true');
    await until('!busy && turns.at(-1).status==="done"', 'Markdown 回答没有完成');
    assert.equal(await evaluate('turns.at(-1).replyNode.querySelectorAll(".katex").length'), 4);
    assert.equal(await evaluate('turns.at(-1).replyNode.querySelectorAll("table tbody tr").length'), 1);
    assert.equal(await evaluate('turns.at(-1).replyNode.querySelectorAll("ul ul li").length'), 1);
    assert.equal(await evaluate('turns.at(-1).replyNode.querySelectorAll("img,script,iframe").length'), 0);
    assert.equal(await evaluate('turns.at(-1).replyNode.querySelector("a").getAttribute("href")'), 'https://example.com/docs');
    await evaluate('turns.at(-1).replyNode.querySelector(".code-copy").click();true');
    await until('window.__markdownCopies.length===2', '流式完成后代码复制失效');
    assert.equal(await evaluate('window.__markdownCopies[1]'), code);
    await evaluate('turns.at(-1).copyNode.click();true');
    await until('window.__markdownCopies.length===3', '整条回答复制失效');
    assert.equal(await evaluate('window.__markdownCopies[2]'), answer);
    assert.equal(await evaluate('turns.at(-1).copyNode.textContent'), '已复制');
    assert.equal(await evaluate('document.querySelectorAll(".message-assistant .answer-copy").length'), await evaluate('turns.length'));

    // 字体必须随包提供；小窗口中公式、代码和表格只能在各自区域横向滚动。
    await evaluate('document.fonts.ready.then(()=>true)');
    assert.equal(await evaluate('document.fonts.check(\'16px "KaTeX_Main"\')'), true);
    await until('conversation.scrollHeight-conversation.scrollTop-conversation.clientHeight<40', '公式和字体重排后没有保持最新回答可见');
    await evaluate('navigator.clipboard.writeText=async()=>{throw new Error("fixture: clipboard denied")};turns.at(-1).copyNode.click();true');
    await until('turns.at(-1).copyNode.textContent==="复制失败"', '剪贴板失败时没有给出反馈');
    window.setSize(440, 360);
    await new Promise(resolve => setTimeout(resolve, 80));
    assert.equal(await evaluate('document.documentElement.scrollWidth<=innerWidth'), true);
    assert.equal(window.getSize()[1], 360);
    await until('turns.at(-1).copyNode.textContent==="复制回答"', '复制反馈结束后按钮没有恢复');
    // 仅在验收窗口里暂时放大并采集两种主题，便于检查公式和代码的实际排版。
    window.setSize(760, 640);
    for (const theme of ['light', 'dark']) {
      nativeTheme.themeSource = theme;
      await evaluate('turns.at(-1).replyNode.closest(".message-assistant").scrollIntoView({block:"start"});new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))');
      writeFileSync(process.env.DAFEIYU_UI_OUTPUT + '-markdown-' + theme + '.png', (await window.webContents.capturePage()).toPNG());
    }
    return ['流式公式、代码高亮、表格和嵌套列表正常渲染', '代码块与每条回答独立复制，复制内容保持原样', '公式字体本地加载，小窗口与手动高度保持正常'];
  } finally {
    await evaluate('window.__restoreMarkdownClipboard();true');
    nativeTheme.themeSource = originalTheme;
    window.setSize(...originalSize);
  }
};
