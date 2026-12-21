// Update check against the GitHub releases of the project. It only asks which versions exist and
// opens the release page in the browser; nothing is downloaded or installed by the app itself.
const API = 'https://api.github.com/repos/disc0veryHL/captura/releases?per_page=30';
const PAGE = 'https://github.com/disc0veryHL/captura/';

// "2.1.0-beta.2" -> { n: [2,1,0], pre: ['beta','2'] | null }; a leading "v" is ignored
function parse(v) {
  const m = /^v?(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?/.exec(String(v).trim());
  return m ? { n: [+m[1], +m[2], +m[3]], pre: m[4] ? m[4].split('.') : null } : null;
}

// semver order: a pre-release is older than its release
export function cmp(a, b) {
  const x = parse(a), y = parse(b);
  if (!x || !y) return null;
  for (let i = 0; i < 3; i++) if (x.n[i] !== y.n[i]) return x.n[i] < y.n[i] ? -1 : 1;
  if (!x.pre || !y.pre) return x.pre === y.pre ? 0 : x.pre ? -1 : 1;
  for (let i = 0; i < Math.min(x.pre.length, y.pre.length); i++) {
    const p = x.pre[i], q = y.pre[i];
    if (p === q) continue;
    const num = /^\d+$/.test(p) && /^\d+$/.test(q);
    return (num ? +p < +q : p < q) ? -1 : 1;
  }
  return Math.sign(x.pre.length - y.pre.length);
}

// newest release newer than `current`; pre-releases only count when `beta` is on
export function pick(releases, current, beta) {
  return (Array.isArray(releases) ? releases : [])
    .filter((r) => !r.draft && (beta || !r.prerelease) && String(r.html_url).startsWith(PAGE) && cmp(r.tag_name, current) === 1)
    .sort((a, b) => cmp(b.tag_name, a.tag_name))[0] || null;
}

export const openPage = (url) => String(url).startsWith(PAGE) && window.lumenNative?.win('open-url', url);

// -> { tag, url } when a newer version exists, null when up to date; throws when GitHub cannot be reached
export async function checkForUpdate(beta) {
  const current = await window.lumenNative.win('app-version');
  const res = await fetch(API, { headers: { Accept: 'application/vnd.github+json' } });
  if (!res.ok) throw new Error('GitHub answered ' + res.status);
  const r = pick(await res.json(), current, beta);
  return r ? { tag: r.tag_name, url: r.html_url } : null;
}
