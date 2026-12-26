const el = id => document.getElementById(id);
let session = '';
async function post(path, data = {}) {
  const res = await fetch('/'+path, {method:'POST', headers:{'Content-Type':'application/json','X-Session':session},body:JSON.stringify(data)});
  if (!res.ok) throw new Error(res.status === 403 ? 'Pairing failed or session expired.' : 'Request rejected. Check the desktop app.');
  return res.json();
}
function handle(id, event, fn) {
  el(id).addEventListener(event, async e => {
    e.preventDefault();
    el('notice').textContent = '';
    try { await fn(); } catch (error) { el('notice').textContent = error.message; }
  });
}
async function refresh() {
  const rows = await post('list');
  el('items').replaceChildren(...rows.map(r => {
    const li = document.createElement('li');
    li.textContent = r.fileName+' · '+r.status+(r.size ? ' · '+Math.floor(100*r.downloaded/r.size)+'%' : '');
    return li;
  }));
}
handle('pair','submit', async () => {
  session = (await post('pair', {code:el('pair').elements.code.value})).session;
  el('pair').reset();
  el('pair').hidden = true;
  el('controls').hidden = false;
  el('qr').hidden = !('BarcodeDetector' in window);
  await refresh();
});
handle('refresh','click', refresh);
handle('add','submit', async () => {
  await post('add',{url:el('add').elements.url.value});
  el('add').reset();
  el('notice').textContent = 'Sent. Start the download from JDM.';
  await refresh();
});
handle('image','change',async () => {
  const image = el('image').files[0];
  if (!image || image.size > 12000000) throw new Error('Choose an image under 12 MB.');
  const bitmap = await createImageBitmap(image);
  try {
    const [result] = await new BarcodeDetector({formats:['qr_code']}).detect(bitmap);
    if (!result || !/^https?:\/\//i.test(result.rawValue)) throw new Error('No HTTP(S) link found.');
    el('add').elements.url.value = result.rawValue;
  } finally { bitmap.close(); }
});
