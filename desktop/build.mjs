/** 构建独立入口与共用核心，桌面渲染器沿用原项目实现。 */
import { build } from 'esbuild';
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
