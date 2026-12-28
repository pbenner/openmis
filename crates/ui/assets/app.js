import initialize, { start } from './openmis_ui.js';

try {
  await initialize();
  await start();
} catch (_) {
  const root = document.getElementById('app');
  root.replaceChildren();
  const main = document.createElement('main');
  main.className = 'startup';
  main.setAttribute('role', 'alert');
  const heading = document.createElement('h1');
  heading.textContent = 'Your workspace could not open';
  const detail = document.createElement('p');
  detail.textContent = 'Reload the page to try again. Contact your installation administrator if the problem continues.';
  const retry = document.createElement('button');
  retry.textContent = 'Reload page';
  retry.addEventListener('click', () => window.location.reload());
  main.append(heading, detail, retry);
  root.append(main);
}
