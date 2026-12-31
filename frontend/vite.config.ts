import { defineConfig } from 'vite'
import vue from '@vitejs/plugin-vue'
import tailwindcss from '@tailwindcss/vite'
import CodexProxyUI from '@codex-proxy/ui/vite'

export default defineConfig({
  base: './',
  // The host UI kit also ships hover rules and animations. Apply the same
  // touch and motion policy to its generated styles and to our own sheets.
  css: { postcss: { plugins: [{
    postcssPlugin: 'inspection-interactions',
    OnceExit(root, { postcss }) {
      root.walkRules(rule => {
        if (!rule.selector.includes(':hover')) return
        const parent = rule.parent
        if (parent?.type === 'atrule' && parent.params.includes('pointer: fine')) return
        const hover = rule.selectors.filter(s => s.includes(':hover'))
        const rest = rule.selectors.filter(s => !s.includes(':hover'))
        const media = postcss.atRule({name:'media',params:'(hover: hover) and (pointer: fine)'})
        media.append(rule.clone({selector:hover.join(', ')}))
        rule.before(media)
        if (rest.length) rule.selectors = rest
        else rule.remove()
      })
      root.walkDecls(/^(transition|animation)$/, decl => {
        decl.value = decl.value.replace(/\bease-in\b/g, 'var(--ease-out)')
      })
    },
  }] } },
  plugins: [vue(), tailwindcss(), CodexProxyUI(), {
    name: 'plugin-classic-script',
    transformIndexHtml: { order: 'post', handler: (html: string) => html.replace('type="module" crossorigin', 'defer') },
  }],
  build: { modulePreload: false, cssCodeSplit: false, rolldownOptions: {
    output: { format: 'iife', codeSplitting: false, entryFileNames: 'app.js', assetFileNames: 'app.[ext]' },
  } },
})
