/** 构建独立入口与共用核心，桌面渲染器沿用原项目实现。 */
import { build } from 'esbuild';
import { readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';
const root = process.cwd();
await build({
  entryPoints: ['desktop/main.mjs'], outfile: 'lib/desktop.js', platform: 'node', format: 'esm', target: 'node22', bundle: true,
  external: ['@electron/get', '@electron-internal/extract-zip'],
  alias: {
    '@deepseek-ai/dsh-home-paths': path.join(root, 'src/standalone/shims/dsh-home-paths.ts'),
    '@deepseek-ai/dsh-credentials': path.join(root, 'src/standalone/shims/dsh-credentials.ts'),
    '@deepseek-ai/dsh-llm': path.join(root, 'src/standalone/shims/dsh-llm.ts'),
  },
  banner: { js: "#!/usr/bin/env node\nimport { createRequire as __desktopRequire } from 'node:module'; const require = __desktopRequire(import.meta.url);" },
});
console.log('大肥鱼独立入口构建完成');

// 浏览器与桌面复用同一份几何函数，避免运行时仍使用旧的共享核心。
await build({entryPoints:['src/shared/index.ts'],outfile:'runtime/electron-helper/shared-core.js',
  platform:'browser',format:'iife',globalName:'PetShared',target:'es2020',bundle:true});

// 设置页与桌宠共用上游动作频率的纯计算，避免表单和运行时规则不一致。
await build({entryPoints:['src/shared/weights.ts'],outfile:'lib/pet-weights.js',platform:'browser',format:'iife',globalName:'PetWeights',target:'es2020',bundle:true});

// Markdown、公式和高亮全部本地打包；Node 单测仍直接导入原始渲染模块。
await build({entryPoints:['desktop/assistant-markdown.mjs'],outfile:'lib/assistant-markdown.js',
  platform:'browser',format:'iife',globalName:'AssistantMarkdown',target:'es2020',bundle:true,minify:true});
// 公式字体随 CSS 一起落盘，离线和便携发行包均不依赖 CDN。
await build({entryPoints:['node_modules/katex/dist/katex.min.css'],outfile:'lib/assistant-markdown.css',
  bundle:true,minify:true,assetNames:'markdown-fonts/[name]',
  loader:{'.woff2':'file','.woff':'file','.ttf':'file'}});
// 随编译产物保留第三方排版库及其依赖的许可证，发行包无需安装这些开发依赖。
const markdownLicenses = ['markdown-it/LICENSE', '@mdit/plugin-katex/LICENSE', '@mdit/plugin-tex/LICENSE',
  '@mdit/helper/LICENSE', 'katex/LICENSE', 'highlight.js/LICENSE', 'linkify-it/LICENSE', 'mdurl/LICENSE',
  'uc.micro/LICENSE.txt', 'entities/LICENSE', 'punycode.js/LICENSE-MIT.txt'];
const notices = await Promise.all(markdownLicenses.map(async file => file + '\n' + await readFile(path.join(root, 'node_modules', file), 'utf8')));
await writeFile('lib/assistant-markdown-LICENSES.txt', notices.join('\n\n'));
