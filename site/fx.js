// Effects, loaded after 'load'; the page is complete without them. Debug: ?cursor=X,Y, ?ring=0..1, ?fx=debug.

// 'off': no canvas; 'still': one frame; 'live': the loop
export const gate = ({ fx, webgl, motion, fine, software, hook }) =>
  !fx || !webgl ? 'off' : motion && fine && (!software || hook) ? 'live' : 'still';
export const renderScale = (w, h, dpr) => Math.min(Math.min(dpr || 1, 1) * 0.75, Math.sqrt(1.2e6 / Math.max(1, w * h)));
// exponential follow; dt is clamped so a 0 or NaN step can't break it
export const follow = (v, to, dt, tau) => v + (to - v) * (1 - Math.exp(-Math.min(64, Math.max(1, dt || 1)) / tau));
export const ringAt = k => { k = Math.min(1, Math.max(0, k)); return { r: 1 - (1 - k) ** 2, a: (1 - k) ** 1.5 }; };
export const isSoftware = gpu => /SwiftShader|Basic Render|llvmpipe|softpipe|Software/i.test(gpu || '');

const VS = `#version 300 es
void main(){ vec2 p = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2); gl_Position = vec4(p * 2. - 1., 0., 1.); }`;
// The aurora of the Rustcord design (src/theme/glass.rs, preset Aurora): four glows and the ray curtain over Ink,
// in the app's 1440 x 900 reference frame stretched to the viewport, then grain. The lights on top follow the
// cursor, the window and the Download button in the room colour C.
const FS = `#version 300 es
precision highp float;
uniform vec2 R; uniform float G, K; uniform vec3 M, L, C; uniform vec4 P, B;
out vec4 o;
const vec2 REF = vec2(1440., 900.);
float hs(vec2 q){ return fract(sin(dot(q, vec2(12.9898, 78.233))) * 43758.5453); }
float vn(vec2 x){ vec2 i = floor(x), f = x - i; f *= f * (3. - 2. * f);
return mix(mix(hs(i), hs(i + vec2(1, 0)), f.x), mix(hs(i + vec2(0, 1)), hs(i + 1.), f.x), f.y); }
// 0 at the centre of the ellipse (centre and radii as fractions of REF, turned by deg), 1 on its edge
float el(vec2 p, vec2 at, vec2 r, float deg){ float a = radians(-deg), s = sin(a), c = cos(a); vec2 d = p - at * REF;
return length(vec2(c * d.x - s * d.y, s * d.x + c * d.y) / (r * REF)); }
vec3 ov(vec3 px, vec4 c){ return px + (c.rgb - px) * c.a; }
void main(){
vec2 fc = gl_FragCoord.xy, p = vec2(fc.x, R.y - fc.y) / R * REF; float k = 1. / R.y, t;
vec3 col = vec3(.027, .024, .051);
t = el(p, vec2(.153, .156), vec2(.542, .522), 24.);
vec4 a0 = vec4(.643, .169, .918, .68), a1 = vec4(.557, .141, .816, .36), a2 = vec4(.337, .082, .573, .12), a3 = vec4(.188, .043, .333, 0);
if (t < 1.) col = ov(col, t < .3 ? mix(a0, a1, t / .3) : t < .62 ? mix(a1, a2, (t - .3) / .32) : mix(a2, a3, (t - .62) / .38));
t = el(p, vec2(.417, .033), vec2(.278, .122), 64.);
if (t < 1.) col = ov(col, vec4(.769, .420, 1., .28 * (1. - t)));
t = el(p, vec2(.826, 1.067), vec2(.569, .40), -6.);
vec4 c0 = vec4(.141, .780, .698, .58), c1 = vec4(.082, .604, .557, .24), c2 = vec4(.047, .365, .361, 0);
if (t < 1.) col = ov(col, t < .4 ? mix(c0, c1, t / .4) : mix(c1, c2, (t - .4) / .6));
t = el(p, vec2(.993, .80), vec2(.208, .244), 0.);
if (t < 1.) col = ov(col, vec4(.310, .890, .824, .20 * (1. - t)));
// the ray curtain: value noise stretched along y, kept to the purple glow by a mask
vec2 nq = p * vec2(.016, .0011); float n = .5 + (vn(nq) - .5) + (vn(nq * 2. + 17.) - .5) / 2.;
col = ov(col, vec4(.780, .502, 1., smoothstep(.44, .9, n) * .45 * clamp(1. - el(p, vec2(.181, .133), vec2(.444, .422), 24.), 0., 1.)));
// lights: behind the window or the Download button, the halo round the stuck window, the click ring, the cursor
vec2 dl = (fc - L.xy) * k, dm = (fc - M.xy) * k, bq = max(abs(fc - B.xy) - B.zw, 0.);
float rp = (length(fc - P.xy) - P.z) * k, wave = P.w * exp(-rp * rp * 300.);
float halo = K * exp(-length(bq) * k * mix(9., 18., smoothstep(0., .06, (B.y - B.w - fc.y) * k)));
float cur = M.z * exp(-dot(dm, dm) * mix(10., 22., G)) * mix(.05, .09, G);
col += C * (.10 * L.z * exp(-dot(dl, dl) * 1.1) + .14 * halo + .08 * wave + cur);
col = ov(col, vec4(1, 1, 1, clamp(.08 * hs(fc + .5) - .02, 0., 1.))); // grain, max ~15/255 like the app's tile
col += (hs(fc.yx + 3.1) - .5) / 255.;
o = vec4(col, 1.);
}`;
// room light per screen: Bloom for chat, live pink for Voice, Tide for Spotify, lilac for Ctrl+K, grey for the Discord design
const ROOM = [[.643, .169, .918], [.941, .384, .753], [.173, .796, .714], [.78, .50, 1.0], [.55, .52, .68]];

export function start(q) {
  const d = document.documentElement, fine = matchMedia('(hover: hover) and (pointer: fine)');
  const stat = window.__fx = { frames: 0, drawn: 0, ms: 0, max: 0, avg: 0, stage: 0, stageN: 0, mode: 'off', gpu: '', w: 0, h: 0 };
  const fake = (q.get('cursor') || '').split(',').map(Number), hasFake = fake.length === 2 && fake.every(Number.isFinite);
  const ringFix = q.has('ring') ? +q.get('ring') : null, debug = q.get('fx') === 'debug';
  const hook = hasFake || ringFix !== null;
  let dbgm; if (debug || hasFake) import('./fx-debug.js').then(m => { dbgm = m; if (hasFake) m.arrow(fake[0], fake[1]); if (debug) m.report(stat, performance.now()); });
  if (hook) d.classList.add('fx-shot');
  const win = document.querySelector('.win'), hero = document.querySelector('.hero'), lit = [...document.querySelectorAll('.lit')];

  const cv = document.createElement('canvas');
  cv.className = 'field'; cv.setAttribute('aria-hidden', 'true');
  const gl = cv.getContext('webgl2', { alpha: false, antialias: false, depth: false, stencil: false, powerPreference: 'low-power', preserveDrawingBuffer: hook });
  const prog = gl && (() => {
    const p = gl.createProgram();
    for (const [type, src] of [[gl.VERTEX_SHADER, VS], [gl.FRAGMENT_SHADER, FS]]) {
      const sh = gl.createShader(type); gl.shaderSource(sh, src); gl.compileShader(sh); gl.attachShader(p, sh);
    }
    gl.linkProgram(p);
    return gl.getProgramParameter(p, gl.LINK_STATUS) ? p : null;
  })();
  const dbg = prog && gl.getExtension('WEBGL_debug_renderer_info');
  stat.gpu = dbg ? gl.getParameter(dbg.UNMASKED_RENDERER_WEBGL) : '';
  const mode = stat.mode = gate({ fx: true, webgl: !!prog, motion: d.classList.contains('motion'), fine: hasFake || fine.matches, software: isSoftware(stat.gpu), hook });
  if (mode === 'off') { d.classList.add('nolight'); return; }

  gl.useProgram(prog);
  const U = Object.fromEntries('RGMLPCBK'.split('').map(n => [n, gl.getUniformLocation(prog, n)]));
  let live = mode === 'live', W = 0, H = 0, s = 1, raf = 0, last = 0, dirty = true, dead = false;
  let px = -1e4, py = -1e4, cx = -1e4, cy = -1e4, ms = 0, msT = 0, g = 0, bx = 0, by = 0, lx = null, ly = 0, pu = null, lastRing = -1e9;
  let lz = hook || !live ? (hook ? 1 : 0.8) : 0, rampT = null, opening = live && !hook, room = ROOM[0].slice();
  if (hasFake) { px = cx = fake[0]; py = cy = fake[1]; ms = msT = 1; }
  if (ringFix !== null && live) pu = { x: 0, y: 0, t: ringFix, dur: Infinity, reach: 0, fix: true };

  const size = () => {
    s = renderScale(d.clientWidth, innerHeight, devicePixelRatio);
    W = d.clientWidth; H = innerHeight;
    cv.width = Math.round(W * s); cv.height = Math.round(H * s);
    gl.viewport(0, 0, cv.width, cv.height);
    stat.w = cv.width; stat.h = cv.height;
  };
  const ready = () => !d.classList.contains('stage') || ((win.classList.contains('go') || d.classList.contains('go')) && !win.getAnimations().some(a => a.playState === 'running'));
  const put = (el, k, v) => { if (el[k] !== v) { el[k] = v; k[0] === '-' ? el.style.setProperty(k, v) : el.style[k] = v; } };
  const edge = (el, x, y, a) => { put(el._edge, 'transform', `translate(${x.toFixed(1)}px, ${y.toFixed(1)}px)`); put(el._edge, 'opacity', a.toFixed(2)); };

  const step = (now, dt) => {
    const t0 = performance.now();
    // reads first, then writes
    const stage = live && d.classList.contains('stage'), wr = win.getBoundingClientRect(), br = lit[lit.length - 1].getBoundingClientRect(), y = scrollY;
    let near = null, nd = 1e9;
    if (live && ms + msT > 0.01) for (const b of lit) {
      const r = b.getBoundingClientRect(); if (!r.width) continue;
      const e = Math.hypot(Math.max(r.left - cx, 0, cx - r.right), Math.max(r.top - cy, 0, cy - r.bottom));
      if (e < nd) { nd = e; near = [b, r]; }
    }
    if (opening && ready()) {
      opening = false;
      if (y > hero.offsetHeight / 2) lz = 1; // opened scrolled down: no ring
      else { rampT = now; pu = { x: wr.left + wr.width / 2, y: wr.top + wr.height * 0.3, t: 0, dur: 1400, reach: Math.hypot(Math.max(wr.left + wr.width / 2, W - wr.left - wr.width / 2), Math.max(wr.top + wr.height * .3, H - wr.top - wr.height * .3)) }; }
    }
    if (pu && pu.fix) { pu.x = wr.left + wr.width / 2; pu.y = wr.top + wr.height * 0.3; pu.reach = Math.hypot(Math.max(pu.x, W - pu.x), Math.max(pu.y, H - pu.y)); }
    cx = follow(cx, px, dt, 70); cy = follow(cy, py, dt, 70); ms = follow(ms, msT, dt, 140);
    const gT = near ? Math.max(0, 1 - nd / 110) : 0; g = follow(g, gT, dt, 70);
    if (near) { const kb = g < 0.02 ? 1 : follow(0, 1, dt, 70); bx += (near[1].left + near[1].width / 2 - bx) * kb; by += (near[1].top + near[1].height / 2 - by) * kb; }
    const wx = cx + (bx - cx) * g * 0.75, wy = cy + (by - cy) * g * 0.75;
    // the light sits behind the window, else behind the lower Download button
    const onWin = wr.bottom > 0 && wr.top < H;
    const hr = live ? null : lit[0].getBoundingClientRect(); // still: light the hero Download button, the window is a list item
    const tx = hr ? hr.left + hr.width / 2 : onWin ? wr.left + wr.width / 2 : br.left + br.width / 2, ty = hr ? hr.top + hr.height / 2 : onWin ? wr.top + wr.height * 0.45 : br.top + br.height / 2;
    if (lx === null) { lx = tx; ly = ty; } else { lx = follow(lx, tx, dt, 70); ly = follow(ly, ty, dt, 70); }
    if (rampT !== null) { const k = Math.min(1, (now - rampT) / 1200); lz = 1 - (1 - k) ** 4; if (k >= 1) rampT = null; }
    if (pu && !pu.fix && (pu.t += dt / pu.dur) >= 1) pu = null;
    const want = ROOM[stage && onWin ? win._i || 0 : 0]; let dr = 0;
    for (let j = 0; j < 3; j++) { room[j] = follow(room[j], want[j], dt, 180); dr += Math.abs(want[j] - room[j]); }
    const settling = live && (dr > 0.004 || (pu && !pu.fix) || rampT !== null || opening || Math.abs(tx - lx) + Math.abs(ty - ly) > 0.3
      || Math.abs(px - cx) + Math.abs(py - cy) > 0.3 || Math.abs(msT - ms) > 0.005 || Math.abs(gT - g) > 0.005);
    if (dirty || settling || !live) { // the aurora is still: draw only while a light moves
      const rg = pu ? ringAt(pu.t) : null;
      gl.uniform2f(U.R, cv.width, cv.height); gl.uniform1f(U.G, g);
      gl.uniform3f(U.M, wx * s, (H - wy) * s, ms); gl.uniform3f(U.L, lx * s, (H - ly) * s, lz); gl.uniform3f(U.C, room[0], room[1], room[2]);
      gl.uniform4f(U.P, rg ? pu.x * s : 0, rg ? (H - pu.y) * s : 0, rg ? rg.r * pu.reach * s : 0, rg ? rg.a : 0);
      gl.uniform4f(U.B, (wr.left + wr.width / 2) * s, (H - wr.top - wr.height / 2) * s, wr.width / 2 * s, wr.height / 2 * s);
      gl.uniform1f(U.K, stage ? lz * Math.min(1, Math.max(0, ((win._p ?? 1) - .8) * 5)) : 0);
      gl.drawArrays(gl.TRIANGLES, 0, 3); stat.drawn++;
      if (!cv.classList.contains('on')) requestAnimationFrame(() => cv.classList.add('on'));
    }
    if (stage) {
      const amp = 1 - (win._p ?? 1), nx = Math.max(-1, Math.min(1, (cx - (wr.left + wr.width / 2)) / (W / 2)));
      const ny = Math.max(-1, Math.min(1, (cy - (wr.top + wr.height / 2)) / (H / 2)));
      put(win, '--ry', (nx * 3 * amp * ms).toFixed(2) + 'deg'); put(win, '--rx', (-ny * 2 * amp * ms).toFixed(2) + 'deg');
      edge(win, cx - wr.left, cy - wr.top, ms);
    }
    for (const b of lit) if (b._edge) edge(b, near && near[0] === b ? cx - near[1].left : -999, near && near[0] === b ? cy - near[1].top : -999, near && near[0] === b ? g : 0);
    dirty = false;
    const c = performance.now() - t0;
    stat.frames++; stat.ms += c; stat.max = Math.max(stat.max, c); stat.avg = stat.ms / stat.frames;
    if (debug && stat.frames % 30 === 0) dbgm?.report(stat, now);
    return settling;
  };
  const frame = now => {
    raf = 0;
    if (dead || !live || document.hidden) return;
    const dt = last ? now - last : 16.7; last = now;
    if (step(now, dt)) raf = requestAnimationFrame(frame);
  };
  const kick = () => { dirty = true; if (!raf && live && !dead && !document.hidden) raf = requestAnimationFrame(frame); };
  const pulse = (x, y, dur, reach) => { pu = { x, y, t: 0, dur, reach }; lastRing = performance.now(); kick(); };
  const stop = () => { // reduced motion on, or the GPU context is gone
    live = false; cancelAnimationFrame(raf); raf = 0;
    win.style.setProperty('--rx', '0deg'); win.style.setProperty('--ry', '0deg');
    for (const b of [win, ...lit]) if (b._edge) b._edge.style.opacity = 0;
    pu = null; rampT = null; opening = false; lz = hook ? 1 : 0.8; px = cx; py = cy; ms = msT = g = 0;
    if (!dead) step(performance.now(), 16);
  };

  size();
  document.body.prepend(cv);
  if (live) cv.style.transition = 'none'; // the lz ramp is the switch-on
  cv.addEventListener('webglcontextlost', e => { e.preventDefault(); dead = true; stop(); cv.remove(); d.classList.add('nolight'); });
  addEventListener('resize', () => { size(); live ? kick() : step(performance.now(), 16); });
  if (live) {
    for (const el of [win, ...lit]) {
      const e = document.createElement('span'); e.className = 'edge'; e.setAttribute('aria-hidden', 'true');
      el._edge = e.appendChild(document.createElement('i')); el.append(e);
    }
    for (const b of lit) b.addEventListener('pointerdown', e => {
      if (e.pointerType === 'touch' || performance.now() - lastRing < 400) return; // max 2.5 rings/s
      const r = b.getBoundingClientRect(); pulse(r.left + r.width / 2, r.top + r.height / 2, 900, H * 0.7);
    });
    addEventListener('pointermove', e => { if (e.pointerType === 'touch' || hasFake) return; px = e.clientX; py = e.clientY; if (cx < -1e3) { cx = px; cy = py; } msT = 1; kick(); }, { passive: true });
    const away = () => { if (!hasFake) { msT = 0; kick(); } };
    d.addEventListener('pointerleave', away); addEventListener('blur', away);
    addEventListener('scroll', kick, { passive: true });
    win.addEventListener('screen', kick);
    document.addEventListener('visibilitychange', () => { if (document.hidden) { cancelAnimationFrame(raf); raf = 0; last = 0; } else { last = 0; kick(); } });
    // shortcut: reduced motion switched off mid-visit needs a reload
    matchMedia('(prefers-reduced-motion: no-preference)').addEventListener('change', e => { if (!e.matches) stop(); });
    kick();
  } else step(performance.now(), 16);
}
