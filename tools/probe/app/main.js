// A window with its own title bar, made the way VS Code makes it.
const { app, BrowserWindow } = require('electron')
app.setPath('userData', process.env.APP_HOME)
app.whenReady().then(() => {
  const w = new BrowserWindow({ x: +process.env.APP_X, y: +process.env.APP_Y, width: 700, height: 500, title: process.env.APP_TITLE, titleBarStyle: 'hidden', titleBarOverlay: { height: 35 }, backgroundColor: '#1f1f1f' })
  w.on('page-title-updated', e => e.preventDefault())
  w.loadURL('data:text/html,<body style="background:%23224">')
  if (process.env.APP_TALL) { const d = require('electron').screen.getDisplayNearestPoint({ x: +process.env.APP_X, y: +process.env.APP_Y }); w.setBounds(d.bounds); console.log(d.bounds) }
  w.maximize()
  if (process.env.APP_FULL) setTimeout(() => w.setFullScreen(true), 1000)
})
