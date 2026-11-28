/** 在真实 Electron 页面验证流式交互；只替换本次页面的问答网络响应。 */
const assert = require('node:assert/strict');

/** 分段控制回答，覆盖生成中输入、停止、错误、滚动和旧接口兼容。 */
module.exports = async function checkAssistantStreaming(window) {
  const evaluate = source => window.webContents.executeJavaScript(source);
  /** 等待可观察的页面状态，不用固定延时猜测模型是否已返回。 */
  async function until(source, message) {
    const deadline = Date.now() + 4000;
    while (Date.now() < deadline) {
      if (await evaluate(source)) return;
      await new Promise(resolve => setTimeout(resolve, 25));
    }
    throw new Error(message);
  }
  /** 通过正式输入框和发送按钮提交，不直接调用渲染函数。 */
  async function ask(text) {
    await evaluate(`input.value=${JSON.stringify(text)};input.dispatchEvent(new Event('input'));document.getElementById('send').click();true`);
  }
  /** 将一段服务端事件送入真实页面的响应流。 */
  async function event(name, data) {
    await evaluate(`window.__streamTest.send(${JSON.stringify(name)},${JSON.stringify(data)});true`);
  }
  await evaluate(`(() => {
    const original = window.fetch.bind(window);
    const fixture = window.__streamTest = { requests: [], sources: [], cancelled: [], json: false };
    window.fetch = async (url, options) => {
      if (url !== '/desktop/assistant/ask') return original(url, options);
      const index = fixture.requests.push(JSON.parse(options.body)) - 1;
      if (fixture.json) { fixture.json = false;return Response.json({reply:'非流式接口仍可使用。'}); }
      return new Response(new ReadableStream({
        start(controller) { fixture.sources[index] = controller; },
        cancel() { fixture.cancelled[index] = true; },
      }), { headers: { 'content-type': 'text/event-stream' } });
    };
    fixture.send = (name, data) => fixture.sources.at(-1).enqueue(new TextEncoder().encode('event: '+name+'\\ndata: '+JSON.stringify(data)+'\\n\\n'));
    fixture.finish = () => { fixture.send('done', {});fixture.sources.at(-1).close(); };
    fixture.restore = () => { window.fetch = original; };
    return true;
  })()`);
  const checks = [];
  // 未拖动边缘前，记录默认高度；长回答不能替用户改变它。
  const defaultHeight = window.getBounds().height;
  try {
    await ask('流式输出测试');
    await until('busy && window.__streamTest.requests.length===1', '没有开始问答请求');
    assert.equal(await evaluate('window.__streamTest.requests[0].stream'), true);
    await event('delta', { text: '第一段已经到达。\n\n' });
    await until(`busy && document.querySelector('.reply').textContent.includes('第一段已经到达')`, '首段回答没有在完成前显示');
    await evaluate(`input.value='下一问草稿';input.dispatchEvent(new Event('input'));input.setSelectionRange(2,2);true`);
    await event('delta', { text: '第二段继续到达。' });
    await until(`document.querySelector('.reply').textContent.includes('第二段继续到达')`, '后续增量未显示');
    assert.equal(await evaluate('input.value'), '下一问草稿');
    assert.equal(await evaluate('input.selectionStart'), 2);
    assert.equal(await evaluate(`document.getElementById('stop').hidden`), false);
    await evaluate('window.__streamTest.finish();true');
    await until(`!busy && turns[0].status==='done'`, '回答没有正常完成');
    checks.push('首段和增量实时显示，输入草稿与光标保持');

    await evaluate(`input.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',isComposing:true,bubbles:true,cancelable:true}));true`);
    assert.equal(await evaluate('window.__streamTest.requests.length'), 1);
    checks.push('中文输入法确认不误发送');

    await ask('停止时保留部分内容');
    await until('busy && window.__streamTest.requests.length===2', '第二次请求没有开始');
    await evaluate(`window.__oldReply=document.querySelector('.reply');true`);
    await event('delta', { text: '这一段需要保留。' });
    await until(`turns[1].replyNode.textContent.includes('需要保留')`, '部分回答没有显示');
    assert.equal(await evaluate(`window.__oldReply===document.querySelector('.reply')`), true);
    await evaluate(`document.getElementById('stop').click();true`);
    await until('!busy && window.__streamTest.cancelled[1]', '停止没有关闭响应连接');
    assert.equal(await evaluate('turns[1].answer'), '这一段需要保留。');
    assert.equal(await evaluate('turns[1].status'), 'cancelled');
    assert.ok(await evaluate(`turns[1].statusNode.textContent.includes('已停止')`));
    checks.push('停止关闭连接并保留部分回答，旧消息不随增量重建');

    await ask('流中报错');
    await until('window.__streamTest.requests.length===3', '错误用例没有发出请求');
    assert.equal(await evaluate('window.__streamTest.requests[2].history.length'), 2);
    await event('delta', { text: '错误前的正文' });
    await event('error', { error: '测试连接中断' });
    await until(`!busy && turns[2].status==='error'`, '流中错误没有退出忙碌状态');
    assert.equal(await evaluate('turns[2].replyNode.textContent.trimEnd()'), '错误前的正文');
    assert.equal(await evaluate('turns[2].statusNode.textContent'), '测试连接中断');
    checks.push('错误保留正文，失败和停止的回答不进入上下文');

    await ask('安全渲染和阅读位置');
    await until('window.__streamTest.requests.length===4', '长回答没有开始');
    await event('delta', { text: '```html\n<img src=x onerror=alert(1)>\n```\n\n' + '这是分段生成的长回答。\n\n'.repeat(100) });
    await until(`turns.at(-1).replyNode.textContent.includes('长回答') && conversation.scrollHeight>conversation.clientHeight`, '长回答没有滚动区域');
    assert.equal(await evaluate('document.querySelectorAll(".reply img,.reply script").length'), 0);
    await evaluate(`conversation.scrollTop=0;conversation.dispatchEvent(new Event('scroll'));true`);
    await event('delta', { text: '\n新增的尾部内容。' });
    await until(`turns.at(-1).replyNode.textContent.includes('尾部内容')`, '尾部内容没有显示');
    await new Promise(resolve => setTimeout(resolve, 80));
    assert.ok(await evaluate('conversation.scrollTop<2'));
    await evaluate('window.__streamTest.finish();true');
    await until('!busy', '长回答没有完成');
    assert.equal(window.getBounds().height, defaultHeight, '未手动调整时长回答改变了窗口高度');
    checks.push('Markdown 安全渲染，向上阅读时不强制滚到底部');

    // 模拟用户拖动边缘后的尺寸；后续回答不应再覆盖手动高度。
    window.setSize(window.getSize()[0], 360);
    await new Promise(resolve => setTimeout(resolve, 80));
    assert.equal(window.getBounds().height, 360);
    await evaluate('window.__streamTest.json=true;true');
    await ask('兼容普通 JSON');
    await until(`!busy && turns.at(-1).answer==='非流式接口仍可使用。'`, '普通 JSON 回答不兼容');
    await until('conversation.scrollHeight-conversation.scrollTop-conversation.clientHeight<40', '新提问没有恢复滚动到最新回答');
    assert.equal(window.getBounds().height, 360, '用户手动调整的高度被回答覆盖');
    checks.push('默认高度保持不变，手动调整后的高度继续保留');
    checks.push(...await require('./assistant-markdown-ui.cjs')(window, { ask, event, until, evaluate }));
    return checks;
  } finally { await evaluate('window.__streamTest.restore();true'); }
};
