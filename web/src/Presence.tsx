import { useRef, useEffect } from "react";
export function Presence({ small = false }: { small?: boolean }) {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const c = ref.current!,
      ctx = c.getContext("2d")!,
      tau = Math.PI * 2;
    const reduce = matchMedia("(prefers-reduced-motion: reduce)");
    const { sin, cos, pow } = Math;
    let last = 0,
      t = 0,
      mx = 0,
      my = 0,
      tx = 0,
      ty = 0,
      energy = 0,
      active = small,
      live = true;
    const pigment = [
      "212,52,8",
      "229,61,11",
      "244,68,9",
      "255,82,15",
      "255,92,22",
      "255,111,45",
      "255,133,70",
      "255,152,96",
      "255,164,116",
    ];
    const shades = pigment.map((rgb) =>
      Array.from(
        { length: 25 },
        (_, i) => "rgba(" + rgb + "," + Math.min(0.97, i / 24) + ")",
      ),
    );
    let awakeUntil = performance.now() + 2800,
      pending = false;
    function wake() {
      awakeUntil = Math.max(awakeUntil, performance.now() + 2400);
      if (!pending && !reduce.matches && !document.hidden && live) {
        pending = true;
        requestAnimationFrame(tick);
      }
    }
    function draw() {
      const count = active ? 112 : 244,
        strands = active ? 46 : 92;
      const w = active ? 210 : 780,
        h = active ? 152 : 566;
      if (c.width !== w) {
        c.width = w;
        c.height = h;
      }
      ctx.clearRect(0, 0, w, h);
      let scale = (w / 3.86) * (1 + energy * 0.06),
        f = t * 0.67;
      let k = 0.8 + sin(0.56 * t) * 0.06 + my * 0.11;
      let co = cos(k),
        si = sin(k),
        roll = -0.34 + 0.1 * sin(t * 0.58) + mx * 0.16;
      let cr = cos(roll),
        sr = sin(roll);
      for (let j = 0; j < strands; j++) {
        const a = (j / strands) * tau,
          ca = cos(a),
          sa = sin(a);
        for (let i = 0; i < count; i++) {
          let u = ((i + (j % 2) * 0.26) / count) * tau;
          const phase = 2 * u + f,
            wave = sin(phase),
            wa = cos(phase),
            b = a + 0.63 * wave + 0.39 * sin(3 * u - 0.49 * f) + 0.17 * t;
          const cb = cos(b),
            sb = sin(b);
          const rad =
            1 +
            0.074 * cos(3 * u + 0.5 * f) +
            0.047 * sin(u + f) +
            (0.4 + 0.113 * wa + 0.045 * sin(3 * u - 0.7 * f)) * cb;
          const X = rad * cos(u),
            Y = rad * sin(u),
            Z =
              0.235 * wave +
              0.082 * cos(3 * u - 0.6 * f) +
              (0.46 - 0.09 * wa) * sb;
          let x = X,
            y = co * Y - si * Z,
            z = Y * si + Z * co;
          let p = scale * (1 - z * 0.058);
          let xx = w * 0.5 + (x * cr - y * sr) * p,
            yy = h * 0.49 + (x * sr + y * cr) * p;
          let l =
            cb * cos(u) * 0.26 +
            sb * 0.54 +
            sin(u) * 0.12 +
            0.14 * cos(phase + 0.4);
          const dot =
            (active ? 1.65 : 2.38) * (0.8 + 0.22 * (1.1 - z)) * (1 - 0.17 * l);
          ctx.fillStyle =
            shades[Math.max(0, Math.min(8, Math.floor(4 - l * 4 + z * 1.3)))][
              Math.max(
                0,
                Math.min(24, Math.round((0.7 - 0.23 * z - 0.16 * l) * 24)),
              )
            ];
          ctx.fillRect(xx - dot / 2, yy - dot / 2, dot, dot);
        }
      }
    }
    function tick(now: number) {
      if (document.hidden || reduce.matches || !live || now > awakeUntil) {
        pending = false;
        return;
      }
      if (now - last > (active ? 70 : 46)) {
        t += Math.min(70, now - last) * 0.001;
        last = now;
        mx += (tx - mx) * 0.09;
        my += (ty - my) * 0.09;
        energy *= 0.88;
        draw();
      }
      requestAnimationFrame(tick);
    }

    const events = new AbortController();
    const opts = { passive: true, signal: events.signal };
    window.addEventListener(
      "pointermove",
      (e) => {
        tx = (e.clientX / innerWidth) * 2 - 1;
        ty = (e.clientY / innerHeight) * 2 - 1;
      },
      opts,
    );
    window.addEventListener(
      "keydown",
      () => {
        energy = Math.min(1, energy + 0.36);
        wake();
      },
      opts,
    );
    c.addEventListener("pointermove", wake, opts);
    draw();
    wake();
    return () => {
      live = false;
      events.abort();
    };
  }, [small]);
  return (
    <canvas
      ref={ref}
      className={small ? "loop compact" : "loop"}
      aria-hidden="true"
    />
  );
}
