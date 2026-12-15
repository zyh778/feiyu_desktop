/** 快捷问答历史对话持久化（assistant-history.json），与 Rust 侧 crates/dafeiyu-ai/src/history.rs 完全对齐。 */
import { chmodSync, existsSync, mkdirSync, readFileSync, renameSync, writeFileSync } from 'node:fs';
import path from 'node:path';

export const ASSISTANT_HISTORY_VERSION = 1;
export const MAX_TURNS_PER_SESSION = 50;
export const MAX_TITLE_CHARS = 48;
const MAX_QUESTION_CHARS = 8000;
const MAX_ANSWER_CHARS = 32000;
const VALID_MODES = new Set(['ask', 'translate', 'summary', 'explain', 'pet']);
let sessionSeq = 1;

export function isValidSessionId(id) {
  return typeof id === 'string' && /^[A-Za-z0-9_-]{1,64}$/.test(id);
}

export function generateSessionId() {
  return `conv-${Date.now()}-${(sessionSeq++).toString(16)}`;
}

export function deriveSessionTitle(question) {
  const collapsed = String(question || '').trim().replace(/\s+/g, ' ');
  if (!collapsed) return '未命名对话';
  const chars = Array.from(collapsed);
  if (chars.length <= MAX_TITLE_CHARS) return collapsed;
  return chars.slice(0, MAX_TITLE_CHARS).join('') + '…';
}

function normalizeMode(mode) {
  return typeof mode === 'string' && VALID_MODES.has(mode) ? mode : 'ask';
}

function truncateChars(text, maxChars) {
  const chars = Array.from(String(text || ''));
  return chars.length <= maxChars ? chars.join('') : chars.slice(0, maxChars).join('');
}

function readRawStore(filePath) {
  try {
    const parsed = JSON.parse(readFileSync(filePath, 'utf8'));
    const rawSessions = Array.isArray(parsed?.sessions) ? parsed.sessions : [];
    const sessions = rawSessions
      .filter(s => s && isValidSessionId(s.id) && Array.isArray(s.turns) && s.turns.length > 0)
      .map(s => ({
        id: s.id,
        title: typeof s.title === 'string' && s.title.trim() ? s.title : deriveSessionTitle(s.turns[0]?.question),
        mode: normalizeMode(s.mode),
        model: typeof s.model === 'string' && s.model.trim() ? s.model.trim() : 'AI',
        createdAt: Number.isFinite(s.createdAt) ? Math.trunc(s.createdAt) : 0,
        updatedAt: Number.isFinite(s.updatedAt) ? Math.trunc(s.updatedAt) : 0,
        turns: s.turns
          .filter(t => t && typeof t.question === 'string' && typeof t.answer === 'string')
          .slice(-MAX_TURNS_PER_SESSION)
          .map(t => ({
            question: t.question,
            answer: t.answer,
            model: typeof t.model === 'string' && t.model.trim() ? t.model.trim() : 'AI',
            mode: normalizeMode(t.mode),
            status: 'done',
            ts: Number.isFinite(t.ts) ? Math.trunc(t.ts) : 0,
          })),
      }))
      .filter(s => s.turns.length > 0)
      .sort((a, b) => b.updatedAt - a.updatedAt);
    return { version: ASSISTANT_HISTORY_VERSION, sessions };
  } catch {
    return { version: ASSISTANT_HISTORY_VERSION, sessions: [] };
  }
}

export function readAssistantHistory(filePath, limit) {
  const cap = Number.isInteger(limit) && limit > 0 ? limit : 0;
  if (cap === 0) return { version: ASSISTANT_HISTORY_VERSION, sessions: [] };
  const store = readRawStore(filePath);
  return { version: ASSISTANT_HISTORY_VERSION, sessions: store.sessions.slice(0, cap) };
}

export function writeAssistantHistory(filePath, store) {
  mkdirSync(path.dirname(filePath), { recursive: true });
  const temp = filePath + '.tmp';
  writeFileSync(temp, JSON.stringify(store, null, 2) + '\n', { mode: 0o600 });
  if (process.platform !== 'win32') chmodSync(temp, 0o600);
  renameSync(temp, filePath);
}

export function recordAssistantHistoryTurn(filePath, limit, { sessionId, mode, model, question, answer }) {
  const trimmedId = typeof sessionId === 'string' ? sessionId.trim() : '';
  const sid = isValidSessionId(trimmedId) ? trimmedId : generateSessionId();
  const cap = Number.isInteger(limit) && limit > 0 ? limit : 0;
  if (cap === 0) {
    if (existsSync(filePath)) writeAssistantHistory(filePath, { version: ASSISTANT_HISTORY_VERSION, sessions: [] });
    return sid;
  }

  const ts = Date.now();
  const modeNorm = normalizeMode(mode);
  const modelNorm = typeof model === 'string' && model.trim() ? truncateChars(model.trim(), 200) : 'AI';
  const turn = {
    question: truncateChars(String(question || '').trim(), MAX_QUESTION_CHARS),
    answer: truncateChars(String(answer || ''), MAX_ANSWER_CHARS),
    model: modelNorm,
    mode: modeNorm,
    status: 'done',
    ts,
  };

  const store = readRawStore(filePath);
  const index = store.sessions.findIndex(s => s.id === sid);
  if (index >= 0) {
    const [existing] = store.sessions.splice(index, 1);
    existing.turns.push(turn);
    if (existing.turns.length > MAX_TURNS_PER_SESSION) {
      existing.turns.splice(0, existing.turns.length - MAX_TURNS_PER_SESSION);
    }
    if (!existing.title?.trim()) existing.title = deriveSessionTitle(question);
    existing.mode = modeNorm;
    existing.model = modelNorm;
    existing.updatedAt = ts;
    store.sessions.unshift(existing);
  } else {
    store.sessions.unshift({
      id: sid,
      title: deriveSessionTitle(question),
      mode: modeNorm,
      model: modelNorm,
      createdAt: ts,
      updatedAt: ts,
      turns: [turn],
    });
  }

  store.sessions.sort((a, b) => b.updatedAt - a.updatedAt);
  store.sessions = store.sessions.slice(0, cap);
  writeAssistantHistory(filePath, store);
  return sid;
}

export function trimAssistantHistory(filePath, limit) {
  const cap = Number.isInteger(limit) && limit > 0 ? limit : 0;
  const store = cap === 0
    ? { version: ASSISTANT_HISTORY_VERSION, sessions: [] }
    : { version: ASSISTANT_HISTORY_VERSION, sessions: readRawStore(filePath).sessions.slice(0, cap) };
  if (existsSync(filePath) || store.sessions.length > 0) writeAssistantHistory(filePath, store);
  return store;
}

export function deleteAssistantHistorySession(filePath, id, limit) {
  const cap = Number.isInteger(limit) && limit > 0 ? limit : 0;
  const store = readRawStore(filePath);
  store.sessions = store.sessions.filter(s => s.id !== id).slice(0, cap);
  writeAssistantHistory(filePath, store);
  return store;
}

export function clearAssistantHistory(filePath) {
  const empty = { version: ASSISTANT_HISTORY_VERSION, sessions: [] };
  writeAssistantHistory(filePath, empty);
  return empty;
}
