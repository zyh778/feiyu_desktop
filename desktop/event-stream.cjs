/** 浏览器和 Node 共用的 SSE 解析器，避免网络分包截断中文或事件边界。 */
(function (root) {
  /** 逐行组装事件；支持 CRLF、单独 CR、多行 data、心跳和尾帧。 */
  async function* readEvents(body, { signal } = {}) {
    if (!body) throw new Error('接口没有返回响应流');
    const reader = body.getReader();
    const decoder = new TextDecoder();
    let buffer = '';
    let data = [];
    let event = '';
    let size = 0;
    const limit = 1048576;
    /** 消费一行；只有空行或流结束时才交付完整事件。 */
    function line(value) {
      if (value === '') {
        const result = data.length ? { event: event || 'message', data: data.join('\n') } : null;
        data = [];event = '';size = 0;
        return result;
      }
      if (value.startsWith(':')) return null;
      const colon = value.indexOf(':');
      const field = colon < 0 ? value : value.slice(0, colon);
      let content = colon < 0 ? '' : value.slice(colon + 1);
      if (content.startsWith(' ')) content = content.slice(1);
      if (field === 'data') { data.push(content);size += content.length; }
      if (field === 'event') event = content;
      if (size > limit) throw new Error('流式响应的单个事件过大');
      return null;
    }
    /** 取消时唤醒正在等待读取的消费者，并终止底层连接。 */
    const abort = () => { void reader.cancel(signal.reason).catch(() => {}); };
    signal?.addEventListener('abort', abort, { once: true });
    try {
      while (true) {
        signal?.throwIfAborted();
        const { value, done } = await reader.read();
        signal?.throwIfAborted();
        buffer += decoder.decode(value, { stream: !done });
        let index;
        while ((index = buffer.search(/[\r\n]/)) !== -1) {
          if (!done && buffer[index] === '\r' && index === buffer.length - 1) break;
          const width = buffer[index] === '\r' && buffer[index + 1] === '\n' ? 2 : 1;
          const result = line(buffer.slice(0, index));
          buffer = buffer.slice(index + width);
          if (result) yield result;
        }
        if (buffer.length + size > limit) throw new Error('流式响应的单个事件过大');
        if (done) {
          if (buffer) line(buffer);
          const result = line('');
          if (result) yield result;
          break;
        }
      }
    } finally {
      signal?.removeEventListener('abort', abort);
      await reader.cancel().catch(() => {});
      reader.releaseLock();
    }
  }
  const api = { readEvents };
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.AssistantStream = api;
})(globalThis);
