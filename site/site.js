const preview = document.querySelector('#preview');
const views = document.querySelectorAll('figcaption a');
for (const view of views) {
  view.addEventListener('click', event => {
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    event.preventDefault();
    for (const item of views) item.removeAttribute('aria-current');
    view.setAttribute('aria-current', 'true');
    preview.src = view.href;
    preview.alt = view.dataset.alt;
    preview.parentElement.href = view.href;
  });
}

const platforms = document.querySelector('.platforms');
const options = platforms.querySelectorAll('button');
function selectPlatform(id) {
  for (const option of options) {
    const panel = document.getElementById(option.getAttribute('aria-controls'));
    panel.hidden = panel.id !== id;
    option.setAttribute('aria-pressed', String(!panel.hidden));
  }
}
for (const option of options) {
  option.addEventListener('click', () => selectPlatform(option.getAttribute('aria-controls')));
}
selectPlatform(navigator.userAgent.includes('Windows') ? 'windows' : 'unix');
platforms.hidden = false;

for (const command of document.querySelectorAll('.command')) {
  const code = command.querySelector('code');
  const button = document.createElement('button');
  button.textContent = 'Copy';
  button.setAttribute('aria-live', 'polite');
  command.append(button);
  let timer;
  button.addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText(code.textContent);
      button.textContent = 'Copied!';
    } catch {
      const range = document.createRange();
      range.selectNodeContents(code);
      const selection = window.getSelection();
      selection.removeAllRanges();
      selection.addRange(range);
      button.textContent = 'Copy manually';
    }
    clearTimeout(timer);
    timer = setTimeout(() => { button.textContent = 'Copy'; }, 2400);
  });
}
