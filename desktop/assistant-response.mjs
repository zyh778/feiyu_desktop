/** 快捷问答的响应传输；老客户端继续接收 JSON，新页面按 SSE 接收增量。 */
import { once } from 'node:events';

/** 逐段转发回复，客户端停止或关闭连接时同时取消模型请求。 */
export async function sendAssistantResponse(req, res, llm, options) {
  const { stream: requestedStream, onComplete, ...generation } = options;
  const streaming = requestedStream === true || req.headers.accept?.includes('text/event-stream');
  const controller = new AbortController();
  const cancel = () => controller.abort();
  res.once('close', cancel);

  /** 遵守网络背压；慢客户端不会让后台无限堆积待发送数据。 */
  async function event(name, data) {
    controller.signal.throwIfAborted();
    if (!res.write('event: ' + name + '\ndata: ' + JSON.stringify(data) + '\n\n')) {
      await once(res, 'drain', { signal: controller.signal });
    }
  }
  try {
    if (streaming) {
      res.writeHead(200, { 'content-type': 'text/event-stream; charset=utf-8', 'cache-control': 'no-cache, no-transform', 'x-accel-buffering': 'no' });
      res.flushHeaders();
    }
    let reply = '';
    let hasText = false;
    for await (const chunk of llm.stream({ ...generation, signal: controller.signal })) {
      if (chunk?.type !== 'text' || typeof chunk.text !== 'string' || !chunk.text) continue;
      hasText ||= Boolean(chunk.text.trim());
      reply += chunk.text;
      if (streaming) await event('delta', { text: chunk.text });
    }
    if (!hasText) throw new Error('模型没有返回内容，请检查接口配置');
    const trimmed = reply.trim();
    const extra = typeof onComplete === 'function' ? await onComplete(trimmed) : null;
    if (streaming) await event('done', extra && typeof extra === 'object' ? extra : {});
    else {
      res.writeHead(200, { 'content-type': 'application/json; charset=utf-8', 'cache-control': 'no-store' });
      res.end(JSON.stringify(extra && typeof extra === 'object' ? { reply: trimmed, ...extra } : { reply: trimmed }));
    }
  } catch (error) {
    if (!res.destroyed && !controller.signal.aborted) {
      const message = String(error.message || error).slice(0, 240);
      if (streaming) await event('error', { error: message });
      else {
        res.writeHead(400, { 'content-type': 'application/json; charset=utf-8', 'cache-control': 'no-store' });
        res.end(JSON.stringify({ error: message }));
      }
    }
  } finally {
    res.off('close', cancel);
    if (!res.destroyed && !res.writableEnded) res.end();
  }
}
