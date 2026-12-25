// Runs in every page before its own scripts.
(() => {
  // The view has no color of its own, so a page without a background gets what
  // a browser would paint it on. Only such a page: with a color on <html>, the
  // background of <body> would no longer be that of the whole page, but a
  // sheet over all that lies behind it (z-index below 0).
  const bare = document.createElement('style');
  bare.textContent = ':where(html){background-color:Canvas}';
  // Pulled past its end, the whole page would move with the finger.
  const firm = document.createElement('style');
  firm.textContent = ':where(html){overscroll-behavior:none}';
  const chosen = document.createElement('style');
  chosen.textContent = '.__comet{outline:3px solid #0a5cff!important;outline-offset:3px;border-radius:6px}';
  const none = (of) => {
    const has = getComputedStyle(of);
    return has.backgroundImage === 'none' && /^(transparent|rgba\(.*, 0\))$/.test(has.backgroundColor);
  };
  const look = () => {
    if (!bare.isConnected) return;
    bare.media = 'not all';
    if (none(document.documentElement) && (!document.body || none(document.body))) bare.media = 'all';
  };
  new MutationObserver((_, seen) => {
    const at = document.head || document.documentElement;
    if (!at) return;
    if (!bare.isConnected) at.prepend(bare, firm, chosen);
    if (!document.body) return;
    seen.disconnect();
    look();
    // Colors change with a class, or with styles that come later.
    const later = new MutationObserver(look);
    for (const of of [document.documentElement, document.body]) later.observe(of, { attributes: true, attributeFilter: ['class', 'style', 'data-theme'] });
    if (document.head) later.observe(document.head, { childList: true });
  }).observe(document, { childList: true, subtree: true });
  addEventListener('load', look, true);
  addEventListener('DOMContentLoaded', look);

  // `__comet(true)` makes the next taps choose something in the page.
  let on = false, held;
  const drop = () => held && held.classList.remove('__comet');
  window.__comet = (now) => {
    on = now;
    if (!on) drop();
  };
  addEventListener('click', (e) => {
    if (!on) return;
    e.preventDefault();
    e.stopPropagation();
    drop();
    held = e.target;
    held.classList.add('__comet');
    window.nsh.postMessage((held.innerText || held.alt || held.tagName).trim().slice(0, 60));
    setTimeout(() => held.scrollIntoView({ block: 'center', behavior: 'smooth' }), 400);
  }, true);
})();
