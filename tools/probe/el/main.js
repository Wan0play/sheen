// What a desktop app made with Electron does: a save dialog, or a download that asks where to.
const {app,BrowserWindow,dialog}=require('electron'); const fs=require('fs');
const [mode,name,dir,log]=process.env.SAVER.split('|');
app.whenReady().then(async()=>{
  const w=new BrowserWindow({width:700,height:500}); await w.loadURL('data:text/html,<title>An app</title><h1>An app</h1>');
  if(mode==='dialog'){ const r=await dialog.showSaveDialog(w,{defaultPath:dir+'\\'+name}); fs.writeFileSync(log,'result='+JSON.stringify(r)); if(r.filePath) fs.writeFileSync(r.filePath,'new content'); app.quit(); }
  else if(mode==='bare'){ const r=await dialog.showSaveDialog(w,{defaultPath:name}); fs.writeFileSync(log,'result='+JSON.stringify(r)); if(r.filePath) fs.writeFileSync(r.filePath,'new content'); app.quit(); }
  else if(mode==='filters'){ const r=await dialog.showSaveDialog(w,{defaultPath:dir+'\\'+name,filters:[{name:'Markdown',extensions:['md']},{name:'All Files',extensions:['*']}]}); fs.writeFileSync(log,'result='+JSON.stringify(r)); if(r.filePath) fs.writeFileSync(r.filePath,'new content'); app.quit(); }
  else { w.webContents.session.on('will-download',(e,i)=>{ i.on('done',(e,s)=>{ fs.writeFileSync(log,'download='+s+' '+i.getSavePath()); app.quit(); }); });
    await w.webContents.executeJavaScript(`(()=>{const a=document.createElement('a');a.href=URL.createObjectURL(new Blob(['new content']));a.download=${JSON.stringify(name)};document.body.append(a);a.click()})()`,true); }
});
