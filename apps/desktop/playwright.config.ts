import { defineConfig } from '@playwright/test'
export default defineConfig({
  testDir: 'tests',
  use: { baseURL: 'http://localhost:1420', launchOptions: { executablePath: process.env.CHROME_BIN } },
  webServer: { command: 'pnpm dev', url: 'http://localhost:1420', reuseExistingServer: false },
})
