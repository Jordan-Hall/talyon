document.addEventListener('click', function (ev) {
  const btn = ev.target.closest('.copy-btn');
  if (!btn) return;
  const targetId = btn.getAttribute('data-copy-target');
  const el = targetId ? document.getElementById(targetId) : null;
  if (!el) return;
  navigator.clipboard.writeText(el.innerText).then(function () {
    const orig = btn.innerText;
    btn.innerText = 'Copied ✓';
    btn.classList.add('ok');
    setTimeout(function () { btn.innerText = orig; btn.classList.remove('ok'); }, 1800);
  });
});