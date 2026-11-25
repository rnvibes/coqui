/**
 * Full-bleed WebGL aurora background for the login screen, with a soft 2D canvas
 * fallback when WebGL is unavailable. Slowly animates subtle layered aurora curtains
 * over a deep night-sky gradient, respects `prefers-reduced-motion`, pauses when
 * the window is hidden, and tears itself down automatically once the canvas leaves the DOM.
 */

const VERT_SRC = `
attribute vec2 a_pos;
varying vec2 v_uv;
void main() {
  v_uv = a_pos * 0.5 + 0.5;
  gl_Position = vec4(a_pos, 0.0, 1.0);
}
`;

const FRAG_SRC = `
precision mediump float;
varying vec2 v_uv;
uniform float u_time;
uniform vec2 u_res;

float hash(vec2 p) {
  return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453123);
}

float noise(vec2 p) {
  vec2 i = floor(p);
  vec2 f = fract(p);
  vec2 u = f * f * (3.0 - 2.0 * f);
  return mix(
    mix(hash(i + vec2(0.0, 0.0)), hash(i + vec2(1.0, 0.0)), u.x),
    mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), u.x),
    u.y
  );
}

float fbm(vec2 p) {
  float v = 0.0;
  float a = 0.5;
  mat2 rot = mat2(0.80, 0.60, -0.60, 0.80);
  for (int i = 0; i < 4; i++) {
    v += a * noise(p);
    p = rot * p * 2.02;
    a *= 0.5;
  }
  return v;
}

float ribbon(vec2 uv, float t, float freq, float phase, float yCenter, float thickness) {
  float wave = sin(uv.x * freq + t + phase) * 0.14
             + sin(uv.x * freq * 1.9 - t * 0.7 + phase * 1.3) * 0.06
             + (fbm(vec2(uv.x * 1.8 + t * 0.18, phase + t * 0.08)) - 0.5) * 0.22;
  float dy = uv.y - (yCenter + wave);
  // Soft vertical curtain: sharper lower edge, gentler upward fade
  float spread = dy > 0.0 ? thickness * 1.65 : thickness * 0.85;
  float band = exp(-(dy * dy) / (spread * spread));
  float shimmer = 0.72 + 0.28 * fbm(vec2(uv.x * 3.2 - t * 0.12, uv.y * 2.4 + t * 0.1));
  return band * shimmer;
}

void main() {
  vec2 uv = v_uv;
  float aspect = u_res.x / max(u_res.y, 1.0);
  vec2 p = vec2((uv.x - 0.5) * min(aspect, 1.8) + 0.5, uv.y);

  // Slow, calm time scale
  float t = u_time * 0.22;

  // Deep night sky base
  vec3 skyBottom = vec3(0.028, 0.042, 0.078);
  vec3 skyTop    = vec3(0.048, 0.072, 0.135);
  vec3 col = mix(skyBottom, skyTop, smoothstep(0.0, 1.0, uv.y));

  // Subtle ambient zenith glow
  float glow = exp(-dot(p - vec2(0.5, 0.62), p - vec2(0.5, 0.62)) * 2.2);
  col += vec3(0.03, 0.06, 0.11) * glow;

  // Layered aurora ribbons
  float r1 = ribbon(p, t * 0.95, 2.3, 0.4, 0.62, 0.19);
  float r2 = ribbon(p, -t * 0.72, 1.9, 2.6, 0.50, 0.22);
  float r3 = ribbon(p, t * 0.55, 2.8, 4.9, 0.72, 0.20);

  vec3 emerald = vec3(0.11, 0.68, 0.62);
  vec3 sapphire = vec3(0.20, 0.46, 0.88);
  vec3 amethyst = vec3(0.46, 0.30, 0.80);

  // Gentle hue drift along the horizontal span
  vec3 c1 = mix(emerald, sapphire, smoothstep(0.15, 0.85, uv.x + sin(t * 0.4) * 0.15));
  vec3 c2 = mix(sapphire, amethyst, smoothstep(0.1, 0.9, uv.x - cos(t * 0.35) * 0.15));
  vec3 c3 = mix(amethyst, emerald, smoothstep(0.0, 1.0, uv.x * 0.8 + 0.1));

  col += c1 * r1 * 0.34;
  col += c2 * r2 * 0.28;
  col += c3 * r3 * 0.22;

  // Subtle vignette so the center card sits cleanly
  float vig = smoothstep(1.25, 0.25, length((uv - 0.5) * vec2(1.15, 1.0)));
  col *= mix(0.68, 1.0, vig);

  // Tiny dither to avoid 8-bit gradient banding
  col += (hash(gl_FragCoord.xy + fract(u_time)) - 0.5) / 255.0;

  gl_FragColor = vec4(col, 1.0);
}
`;

function compile(gl, type, src) {
  const shader = gl.createShader(type);
  if (!shader) return null;
  gl.shaderSource(shader, src);
  gl.compileShader(shader);
  if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
    gl.deleteShader(shader);
    return null;
  }
  return shader;
}

function initWebGL(canvas) {
  const gl = canvas.getContext('webgl', { alpha: false, antialias: false, depth: false, stencil: false, powerPreference: 'low-power' });
  if (!gl) return null;

  const vs = compile(gl, gl.VERTEX_SHADER, VERT_SRC);
  const fs = compile(gl, gl.FRAGMENT_SHADER, FRAG_SRC);
  if (!vs || !fs) return null;

  const prog = gl.createProgram();
  if (!prog) return null;
  gl.attachShader(prog, vs);
  gl.attachShader(prog, fs);
  gl.linkProgram(prog);
  if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) {
    gl.deleteProgram(prog);
    return null;
  }

  const buf = gl.createBuffer();
  gl.bindBuffer(gl.ARRAY_BUFFER, buf);
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]), gl.STATIC_DRAW);
  const posLoc = gl.getAttribLocation(prog, 'a_pos');
  const timeLoc = gl.getUniformLocation(prog, 'u_time');
  const resLoc = gl.getUniformLocation(prog, 'u_res');

  const resize = () => {
    // Render at slightly softened resolution: aurora is smooth and this keeps GPU use tiny
    const scale = Math.min(window.devicePixelRatio || 1, 1.25) * 0.75;
    const w = Math.max(1, Math.floor((canvas.clientWidth || window.innerWidth) * scale));
    const h = Math.max(1, Math.floor((canvas.clientHeight || window.innerHeight) * scale));
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
      gl.viewport(0, 0, w, h);
    }
  };

  const render = (timeSec) => {
    resize();
    gl.useProgram(prog);
    gl.bindBuffer(gl.ARRAY_BUFFER, buf);
    gl.enableVertexAttribArray(posLoc);
    gl.vertexAttribPointer(posLoc, 2, gl.FLOAT, false, 0, 0);
    gl.uniform1f(timeLoc, timeSec);
    gl.uniform2f(resLoc, canvas.width, canvas.height);
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
  };

  const destroy = () => {
    gl.deleteBuffer(buf);
    gl.deleteProgram(prog);
    gl.deleteShader(vs);
    gl.deleteShader(fs);
    gl.getExtension('WEBGL_lose_context')?.loseContext();
  };

  return { render, destroy };
}

function initFallback2D(canvas) {
  const ctx = canvas.getContext('2d');
  if (!ctx) return null;

  const blobs = [
    { x: 0.25, y: 0.35, r: 0.55, sx: 0.11, sy: 0.08, p: 0.2, color: 'rgba(28, 174, 158, 0.26)' },
    { x: 0.72, y: 0.45, r: 0.60, sx: -0.09, sy: 0.12, p: 2.1, color: 'rgba(56, 122, 224, 0.24)' },
    { x: 0.50, y: 0.28, r: 0.52, sx: 0.07, sy: -0.09, p: 4.3, color: 'rgba(120, 78, 206, 0.22)' },
  ];

  const render = (t) => {
    const w = Math.max(1, Math.floor((canvas.clientWidth || window.innerWidth) * 0.5));
    const h = Math.max(1, Math.floor((canvas.clientHeight || window.innerHeight) * 0.5));
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
    }
    const bg = ctx.createLinearGradient(0, 0, 0, h);
    bg.addColorStop(0, '#0c1322');
    bg.addColorStop(1, '#070b14');
    ctx.fillStyle = bg;
    ctx.fillRect(0, 0, w, h);

    ctx.globalCompositeOperation = 'lighter';
    for (const b of blobs) {
      const cx = (b.x + Math.sin(t * b.sx + b.p) * 0.18) * w;
      const cy = (b.y + Math.cos(t * b.sy + b.p) * 0.12) * h;
      const rad = b.r * Math.max(w, h);
      const g = ctx.createRadialGradient(cx, cy, 0, cx, cy, rad);
      g.addColorStop(0, b.color);
      g.addColorStop(1, 'rgba(0, 0, 0, 0)');
      ctx.fillStyle = g;
      ctx.fillRect(0, 0, w, h);
    }
    ctx.globalCompositeOperation = 'source-over';
  };

  return { render, destroy: () => {} };
}

/**
 * Start the aurora animation on `canvas`. Returns a `stop()` cleanup function;
 * also stops itself automatically if `canvas` is removed from the document.
 */
export function startAurora(canvas) {
  const engine = initWebGL(canvas) || initFallback2D(canvas);
  if (!engine) return () => {};

  const reducedMotion = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
  const t0 = performance.now();
  let rafId = 0;
  let stopped = false;

  const stop = () => {
    if (stopped) return;
    stopped = true;
    cancelAnimationFrame(rafId);
    window.removeEventListener('resize', onResize);
    document.removeEventListener('visibilitychange', onVisibility);
    engine.destroy();
  };

  const drawFrame = (now) => {
    if (stopped) return;
    if (!canvas.isConnected) {
      stop();
      return;
    }
    engine.render((now - t0) / 1000);
    if (!reducedMotion && !document.hidden) {
      rafId = requestAnimationFrame(drawFrame);
    }
  };

  const onResize = () => {
    if (!stopped && canvas.isConnected) engine.render((performance.now() - t0) / 1000);
  };

  const onVisibility = () => {
    if (stopped) return;
    cancelAnimationFrame(rafId);
    if (!document.hidden && !reducedMotion && canvas.isConnected) {
      rafId = requestAnimationFrame(drawFrame);
    }
  };

  window.addEventListener('resize', onResize);
  document.addEventListener('visibilitychange', onVisibility);

  // Initial render (and start loop if motion is allowed)
  engine.render(0);
  if (!reducedMotion) rafId = requestAnimationFrame(drawFrame);

  return stop;
}
