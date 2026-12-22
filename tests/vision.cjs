const { app } = require('electron')
const { mkdtempSync } = require('node:fs')
const { join } = require('node:path')
const { tmpdir } = require('node:os')
app.setPath('userData', mkdtempSync(join(tmpdir(), 'e0-vision-')))
app.whenReady().then(async () => {
  globalThis.exercise = await require('../dist/vision').openExercise()
})
