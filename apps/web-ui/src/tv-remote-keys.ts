import { isTv } from './platform';

declare global {
  interface Window {
    mediaHubRemoteKey?: (key: string) => boolean;
  }
}

const colors: Record<string, string> = {
  ColorF0Red: 'red', ColorF1Green: 'green', ColorF2Yellow: 'yellow', ColorF3Blue: 'blue',
};
const knownKeys = new Set([...Object.keys(colors), 'MediaPlayPause', 'MediaPlay', 'MediaPause',
  'MediaTrackPrevious', 'MediaTrackNext', 'MediaRewind', 'MediaFastForward']);

if (isTv) {
  // Route through the focused DOM element so local controls get first refusal.
  window.mediaHubRemoteKey = key => {
    if (!knownKeys.has(key)) return false;
    const target = document.activeElement ?? document.body;
    return !target.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
  };
  window.addEventListener('keydown', event => {
    const color = colors[event.key];
    if (!color || event.defaultPrevented || event.repeat || event.altKey || event.ctrlKey || event.metaKey) return;
    const active = document.activeElement;
    if (!(active instanceof HTMLElement) || active.matches('input:not([type=range]), textarea, select, [contenteditable=true]')) return;
    // Never look outside the focused item or an open modal. Ambiguous or disabled actions are no-ops.
    const dialog = document.querySelector('dialog[open]');
    if (dialog && !dialog.contains(active)) return;
    const scope = active.closest('[data-tv-color-scope]');
    if (!scope || scope.closest('[inert]') || (dialog && !dialog.contains(scope))) return;
    const button = [...scope.querySelectorAll<HTMLButtonElement>('button[data-tv-color="' + color + '"]')]
      .find(node => node.closest('[data-tv-color-scope]') === scope && !node.disabled &&
        node.getAttribute('aria-disabled') !== 'true' && node.getClientRects().length > 0 &&
        getComputedStyle(node).visibility !== 'hidden');
    if (button) {
      event.preventDefault();
      button.click();
    } else if (color === 'blue') {
      const info = scope.querySelector<HTMLButtonElement>('button[data-tv-info]');
      if (info && info.closest('[data-tv-color-scope]') === scope && !info.disabled && info.getClientRects().length) {
        event.preventDefault();
        info.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, detail: 0 }));
      }
    }
  });
}
