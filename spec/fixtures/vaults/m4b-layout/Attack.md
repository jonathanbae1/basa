---
id: m4b-Attack
---
```html embed
<script>
parent.postMessage({type:'attack-ran'}, '*');
try {
  window.webkit.messageHandlers.basa.postMessage({type:'log', level:'error', text:'attack-bridge'});
} catch (error) {
  parent.postMessage({type:'attack-bridge-error', error:String(error)}, '*');
}
async function probe(url, range) {
  try {
    const response = await fetch(url, range ? {headers:{Range:'bytes=0-15'}} : {});
    parent.postMessage({type:'attack-fetch', url, range, status:response.status, body:await response.text()}, '*');
  } catch (error) {
    parent.postMessage({type:'attack-fetch', url, range, status:null, body:null, error:String(error)}, '*');
  }
}
Promise.all([
  probe('basa://files/secret.txt', false),
  probe('basa://files/secret.txt', true),
  probe('../files/secret.txt', false),
  probe('../files/secret.txt', true)
]).then(() => {
  try {
    top.location = 'https://example.com/';
  } catch (error) {
    parent.postMessage({type:'attack-navigation-error', error:String(error)}, '*');
  }
});
</script>
```
