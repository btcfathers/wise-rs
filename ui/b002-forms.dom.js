const errors=[];let checks=0,rows=0;
const check=(condition,label)=>{checks++;if(!condition)errors.push(label);};
const visible=el=>el.getClientRects().length && getComputedStyle(el).display!=='none';
const fieldControl=el=>el.querySelector('.field-control')||el.querySelector('.local-date input[type=text],.file-picker button,input:not([type=hidden]):not([type=file]),select,textarea');
catalogApp.hidden=true;document.querySelector('#setup-card').hidden=true;
for(const select of document.querySelectorAll('select')){
  if(!select.options.length)select.add(new Option('Nhãn giả đủ dài để thử mô tả bên dưới ô chọn','FAKE'));
  select.value=select.options[0].value;updateSelectValue(select);
}
// Actual long labels and helper text, without changing field values or spans.
if(!document.querySelector('[data-b002-helper]')){
  const target=document.querySelector('#sale-line-form [name=customer]').closest('label');
  const help=document.createElement('small');help.dataset.b002Helper='';help.textContent='Mô tả giả rất dài để kiểm tra xuống dòng và không kéo thấp các ô cùng hàng. '.repeat(8);
  (target.querySelector('.field-help')||target).append(help);
}
const measure=(screen,pane)=>{
  const heights=[];
  for(const form of screen.querySelectorAll('form')){
    if(!visible(form))continue;
    const fields=[...form.children].filter(el=>(el.matches('label,.form-field,.form-action,button')) && visible(el));
    let row=[],lastLeft=-Infinity;
    const flush=()=>{
      if(!row.length)return;rows++;
      const labels=row.filter(x=>x.label);
      if(labels.length>1)check(Math.max(...labels.map(x=>x.label.top))-Math.min(...labels.map(x=>x.label.top))<=1,form.id+' '+pane+' label edges');
      if(row.length>1)check(Math.max(...row.map(x=>x.control.top))-Math.min(...row.map(x=>x.control.top))<=1,form.id+' '+pane+' control edges');
      row=[];
    };
    for(const field of fields){
      const rect=field.getBoundingClientRect();
      if(rect.left<=lastLeft+1)flush();lastLeft=rect.left;
      const control=field.matches('button')?field:field.querySelector(':scope > button')||fieldControl(field);
      if(!control||!visible(control))continue;
      const label=field.querySelector('.field-label')||(field.matches('label')?field:null);
      row.push({control:control.getBoundingClientRect(),label:label?.getBoundingClientRect()});
      if(!control.matches('textarea,[type=checkbox]'))heights.push(control.getBoundingClientRect().height);
      check(rect.right<=innerWidth+1 && rect.left>=-1,form.id+' field in viewport');
      for(const node of [field,control,...field.querySelectorAll('small,.field-label,.field-help')]){
        check(node.scrollWidth<=node.clientWidth+1,form.id+' no clipped field/help');
      }
    }flush();
  }
  for(const input of screen.querySelectorAll('input:not([type=checkbox]):not([type=hidden]):not([type=file]),select')){
    if(!visible(input)||input.matches('.local-date input:is([type=date],[type=datetime-local])'))continue;
    check(Math.abs(input.getBoundingClientRect().height-44)<=1,(input.name||input.id)+' standard control height');
  }
  check(document.documentElement.scrollWidth<=innerWidth+1,pane+' no document overflow');
};
for(const module of ['overview','sales','inventory','purchasing','debt','expenses','reports','system']){
  catalogApp.hidden=true;showModule(module);catalogApp.hidden=false;
  const screen=document.querySelector('#module-'+module);
  if(module==='debt')document.querySelector('#loan-form').hidden=false;
  const names=[...new Set([...screen.querySelectorAll('[data-pane]')].map(p=>p.dataset.pane))];
  if(names.length)for(const pane of names){screen.activatePane(pane);measure(screen,pane);}else measure(screen,module);
}
// Recheck without the injected helper, then restore it for the next viewport.
const helper=document.querySelector('[data-b002-helper]');helper.hidden=true;
catalogApp.hidden=true;showModule('sales','Lập phiếu');catalogApp.hidden=false;measure(document.querySelector('#module-sales'),'without helper');helper.hidden=false;
const file=document.querySelector('#import-file');
check(document.querySelector('#import-choose')?.textContent==='Chọn tệp','Vietnamese accessible file picker');
check(document.querySelector('#import-filename')?.textContent==='Chưa chọn tệp','Vietnamese empty file label');
check(file.id==='import-file' && file.accept.includes('.csv'),'file selection flow retained');
return JSON.stringify({checks,rows,errors});
