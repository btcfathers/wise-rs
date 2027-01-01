// Invented bridge harness shared by UI regressions and the Rust invoice flow.
const fs=require('node:fs');
const vm=require('node:vm');
function fixture(onCommand,{bridge='global',savedRole=null,storage:sharedStorage=null}={}){
  const html=fs.readFileSync(`${__dirname}/index.html`,'utf8');
  const tags=new Map([...html.matchAll(/<[^>]*\bid="([^"]+)"[^>]*>/g)].map(m=>[`#${m[1]}`,m[0]]));
  const ids=new Set(tags.keys()),storage=sharedStorage||new Map(savedRole?[['wise-role',savedRole]]:[]);
  const elements=new Map(), listeners={}, documentHandlers={}, calls=[];let printed='';
  const document={querySelector(s){if(/^#[\w-]+$/.test(s)&&!ids.has(s))return null;if(!elements.has(s))elements.set(s,{value:'',textContent:'',innerHTML:'',srcdoc:'',hidden:tags.has(s)?/\shidden(?:\s|>)/.test(tags.get(s)):true,attributes:{},setAttribute(k,v){this.attributes[k]=v;},listeners:{},addEventListener(e,h){this.listeners[e]=h;},scrollIntoView(){}});return elements.get(s);},querySelectorAll(s){const attr={'[data-role]':'role','[data-module]':'module','[data-module-screen]':'module-screen','[data-open-module]':'open-module'}[s];if(!attr)return [];return [...html.matchAll(new RegExp('data-'+attr+'="([^" ]+)"','g'))].map(m=>{const el=attr==='module-screen'?this.querySelector('#module-'+m[1]):this.querySelector('[data-'+attr+'="'+m[1]+'"]');if(attr==='module')el.textContent=html.match(new RegExp('data-module="'+m[1]+'"[^>]*>([^<]*)'))[1];el.dataset={[attr.replace(/-([a-z])/g,(_,c)=>c.toUpperCase())]:m[1]};return el;});},addEventListener(e,h){(documentHandlers[e]??=[]).push(h);listeners[e]=h;}};
  const api={async invoke(c,a){calls.push({c,a});if(onCommand)return onCommand(c,a);if(c==='list_sales')return vm.runInContext('sales',context);throw Error(`Unexpected write/read ${c}`);}};
  const window={crypto:require('node:crypto').webcrypto,open(){return {document:{write(h){printed=h;},close(){}}};}};
  if(bridge==='global')window.__TAURI__={core:api};
  if(bridge==='internals')window.__TAURI_INTERNALS__=api;
  const context=vm.createContext({Event,TextDecoder,FormData:class {constructor(form){this.data=form.values;}get(k){return this.data[k];}},document,localStorage:{getItem:k=>storage.get(k)??null,setItem:(k,v)=>storage.set(k,v),removeItem:k=>storage.delete(k)},window});
  vm.runInContext(fs.readFileSync(`${__dirname}/app.js`,'utf8'),context);
  vm.runInContext('writeScope="FAKE-SCOPE"',context);
  return {context,calls,storage,documentEvent:async(type,event={})=>{for(const h of documentHandlers[type]||[])await h(event);},get:s=>document.querySelector(s),click:dataset=>Promise.all((documentHandlers.click||[]).map(h=>h({target:{dataset}}))),html(s,size='A4'){context.input=s;context.paper=size;vm.runInContext('printInvoice(input,paper)',context);return document.querySelector('#invoice-preview')?.srcdoc||printed;}};
}
module.exports={fixture};
