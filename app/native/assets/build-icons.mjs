// Optional regeneration with Playwright, from the desktop SVG source files.
// The application embeds the resulting local mask and index at compile time.
import {readFileSync,writeFileSync} from 'node:fs';
import {createRequire} from 'node:module';
const {chromium}=createRequire(import.meta.url)('playwright');
const source=name=>readFileSync(new URL(name,import.meta.url),'utf8');
const browser=await chromium.launch({executablePath:process.env.JUSTMD_TEST_BROWSER});
try {
  const page=await browser.newPage({offline:true});
  const input={html:source('../../index.html'),prototype:source('../../../docs/ui_design.html'),
               format:source('../../src/editor/formatting.ts'),
               emoji:source('../../src/features/emoji-catalog.ts')};
  const {data,names,catalog}=await page.evaluate(async({html,prototype,format,emoji})=>{
    const doc=new DOMParser().parseFromString(html,'text/html');
    const ref=new DOMParser().parseFromString(prototype,'text/html');
    const paths=new Map();
    const put=(name,svg)=>paths.set(name,svg.cloneNode(true));
    for(const id of ['sidebar-shortcut','enter-focus','preview-mode','edit-mode','editor-modes',
        'title-document-find','win-min','win-close','exit-focus','focus-menu-trigger','tree-new-file',
        'change-folder','dock-to-top','dock-to-bottom','welcome-open','welcome-new','document-find-prev',
        'document-find-next','document-find-close'])put(id,doc.querySelector('#'+id+' svg'));
    for(const name of ['icon-sun','icon-moon','workspace-icon'])put(name,doc.querySelector('svg.'+name));
    for(const name of ['win-max','win-restore']){
      const svg=doc.querySelector('#win-max svg').cloneNode(true);
      svg.querySelectorAll(name==='win-max'?'.restore-icon':'.maximize-icon').forEach(item=>item.remove());
      put(name,svg);
    }
    put('pin-outline',ref.querySelector('#btn-pin-outline svg'));
    put('folder',paths.get('workspace-icon'));
    put('tab-close',paths.get('document-find-close'));
    put('chevron-down',doc.querySelector('#welcome-recents-trigger svg'));
    put('chevron-up',paths.get('document-find-prev'));
    put('document-tab-summary',paths.get('focus-menu-trigger'));
    function path(name,d){
      const svg=paths.get('sidebar-shortcut').cloneNode(false);
      const line=document.createElementNS('http://www.w3.org/2000/svg','path');
      line.setAttribute('d',d);
      svg.append(line);
      put(name,svg);
    }
    path('file','M13 3H6a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V10zM13 3v7h7M8 15h8');
    path('chevron-right','m9 6 6 6-6 6');
    path('chevron-left','m15 6-6 6 6 6');
    path('check','m4 12 5 5L20 6');
    for(const [,name,d] of format.matchAll(/id: "([^"]+)", title: "[^"]+", icon: "([^"]+)"/g)) path(name,d);
    const catalog=[];
    for(const [,id,title,d] of emoji.matchAll(/\{ id: '([^']+)', label: '([^']+)', icon: '([^']+)'/g)){
      const name='emoji-'+id;
      path(name,d);
      catalog.push([name,title].join('\t'));
      if(id==='recent')continue;
      const body=emoji.split(id+': [')[1].split('\n  ]')[0];
      const entries=[...body.matchAll(/\['([^']+)', '([^']+)'\]/g)];
      if(entries.length!==16)throw new Error('Emoji sample size changed for '+id);
      for(const [,value,label] of entries)catalog.push([value,label].join('\t'));
    }
    if(catalog.length!==120)throw new Error('Check category count and emoji parser');
    const canvas=document.createElement('canvas');
    canvas.width=64;
    canvas.height=64*paths.size;
    const context=canvas.getContext('2d');
    let row=0;
    for(const svg of paths.values()){
      svg.setAttribute('width','64');svg.setAttribute('height','64');
      const img=new Image();
      img.src='data:image/svg+xml;charset=utf8,'+encodeURIComponent(new XMLSerializer().serializeToString(svg));
      await img.decode();
      context.drawImage(img,0,64*row++);
    }
    return {data:canvas.toDataURL().split(',')[1],names:[...paths.keys()],catalog};
  },input);
  writeFileSync(new URL('icons.png',import.meta.url),Buffer.from(data,'base64'));
  writeFileSync(new URL('icons.txt',import.meta.url),names.join('\n')+'\n');
  writeFileSync(new URL('emoji.tsv',import.meta.url),catalog.join('\n')+'\n');
} finally {
  await browser.close();
}
