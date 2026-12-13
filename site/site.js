const tour = document.querySelector('#screenshots');
const screenLink = tour.querySelector('.screen');
const shot = screenLink.querySelector('img');
const options = [...tour.querySelectorAll('.choices button')];
options[0].dataset.alt = shot.alt;
let selected = 0;

function choose(index) {
  selected = (index + options.length) % options.length;
  const { image, alt } = options[selected].dataset;
  options.forEach((button, i) => button.setAttribute('aria-pressed', i === selected));
  screenLink.href = 'screenshots/' + image + '.webp';
  shot.src = screenLink.href;
  shot.className = image;
  shot.alt = alt;
  tour.querySelector('[role=status]').textContent = alt;
}

options.forEach((button, i) => button.addEventListener('click', () => choose(i)));
tour.querySelector('.prev').addEventListener('click', () => choose(selected - 1));
tour.querySelector('.next').addEventListener('click', () => choose(selected + 1));
tour.addEventListener('keydown', event => {
  if (!['ArrowLeft', 'ArrowRight'].includes(event.key)) return;
  event.preventDefault();
  choose(selected + (event.key === 'ArrowLeft' ? -1 : 1));
  if (options.includes(event.target)) options[selected].focus();
});

let touchStart;
screenLink.addEventListener('touchstart', event => {
  touchStart = event.touches.length === 1 ? event.touches[0] : null;
}, { passive: true });
screenLink.addEventListener('touchend', event => {
  if (!touchStart) return;
  const end = event.changedTouches[0];
  const dx = end.clientX - touchStart.clientX;
  if (Math.abs(dx) > Math.max(45, Math.abs(end.clientY - touchStart.clientY))) {
    event.preventDefault();
    choose(selected + (dx < 0 ? 1 : -1));
  }
});

const dialog = document.querySelector('dialog');
const install = document.querySelector('#homebrew');
const title = dialog.querySelector('#modal-title');
const closeButton = dialog.querySelector('.close');
dialog.append(install);
function openModal(zoom) {
  dialog.classList.toggle('zoom', zoom);
  install.hidden = zoom;
  title.textContent = zoom ? shot.alt : 'Install with Homebrew';
  if (zoom) dialog.append(shot.cloneNode());
  dialog.showModal();
}
dialog.addEventListener('close', () => dialog.querySelector('img')?.remove());
closeButton.addEventListener('click', () => dialog.close());
dialog.addEventListener('click', event => {
  if (event.target === dialog || event.target.tagName === 'IMG') dialog.close();
});
screenLink.addEventListener('click', event => {
  if (event.metaKey || event.ctrlKey || event.shiftKey) return;
  event.preventDefault();
  openModal(true);
});
document.querySelectorAll('[data-install]').forEach(link => {
  link.addEventListener('click', event => {
    event.preventDefault();
    openModal(false);
  });
});
if (location.hash === '#homebrew') openModal(false);

const copy = install.querySelector('.copy');
const label = copy.querySelector('span');
copy.addEventListener('click', async () => {
  const code = install.querySelector('code');
  try {
    await navigator.clipboard.writeText(code.textContent);
    label.textContent = 'Copied!';
  } catch {
    window.getSelection().selectAllChildren(code);
    label.textContent = 'Selected — press ⌘C';
  }
  setTimeout(() => { label.textContent = 'Copy commands'; }, 2400);
});

const navLinks = document.querySelectorAll('nav a');
function updateNav() {
  navLinks.forEach(link => {
    if (link.hash && link.hash === location.hash) link.setAttribute('aria-current', 'location');
    else link.removeAttribute('aria-current');
  });
}
updateNav();
window.addEventListener('hashchange', updateNav);
