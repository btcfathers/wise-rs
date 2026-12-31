// Invented bridge harness shared by UI regressions and the Rust invoice flow.
const fs=require('node:fs');
const vm=require('node:vm');
function fixture(onCommand){
  const ids=new Set([...fs.readFileSync(`${__dirname}/index.html`,'utf8').matchAll(/id="([^"]+)"/g)].map(m=>`#${m[1]}`));
  const elements=new Map(), listeners={}, calls=[];let printed='';
  const document={querySelector(s){if(/^#[\w-]+$/.test(s)&&!ids.has(s))return null;if(!elements.has(s))elements.set(s,{value:'',textContent:'',innerHTML:'',srcdoc:'',hidden:true,listeners:{},addEventListener(e,h){this.listeners[e]=h;},scrollIntoView(){}});return elements.get(s);},querySelectorAll(){return [];},addEventListener(e,h){listeners[e]=h;}};
  const context=vm.createContext({FormData:class {constructor(form){this.data=form.values;}get(k){return this.data[k];}},document,localStorage:{getItem(){return null;},setItem(){}},window:{open(){return {document:{write(h){printed=h;},close(){}}};},__TAURI__:{core:{async invoke(c,a){calls.push({c,a});if(onCommand)return onCommand(c,a);if(c==='list_sales')return vm.runInContext('sales',context);throw Error(`Unexpected write/read ${c}`);}}}}});
  vm.runInContext(fs.readFileSync(`${__dirname}/app.js`,'utf8'),context);
  return {context,calls,get:s=>document.querySelector(s),click:dataset=>listeners.click({target:{dataset}}),html(s,size='A4'){context.input=s;context.paper=size;vm.runInContext('printInvoice(input,paper)',context);return document.querySelector('#invoice-preview')?.srcdoc||printed;}};
}
module.exports={fixture};
