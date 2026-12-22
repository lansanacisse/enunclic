import { defineConfig } from 'vitest/config';

export default defineConfig({
  define: {
    __API_URL__: JSON.stringify('http://api.test'),
    __GEO_URL__: JSON.stringify('https://geo.test'),
  },
  test: { include: ['tests/**/*.test.ts'] },
});
