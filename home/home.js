(function () {
  "use strict";
  var EMAIL = "anuragpandey2796@gmail.com";
  var DRAFTS = {
    try: ["I want to try Kalki", "Hi Anurag, I saw your page and I'd like to try Kalki. What can it do for me today?"],
    build: ["I want to help build Kalki", "Hi Anurag, I saw your page and I'd like to help build Kalki. Where could someone like me start?"],
    hire: ["A role or project for you", "Hi Anurag, I saw your page. I have some work you may like, and I'd also love to hear about Kalki. When can we talk?"],
    hello: ["Hello, and tell me about Kalki", "Hi Anurag, I just saw your page and wanted to say hello. So, what is Kalki?"]
  };
  var get = function (id) { return document.getElementById(id); };
  var still = matchMedia("(prefers-reduced-motion: reduce)");
  document.documentElement.classList.add("js");

  // The email card: pick a topic, read the draft, decide. Nothing leaves the page by itself.
  var status = get("status"), calm = status.textContent, draft;
  function show(pick) {
    draft = DRAFTS[pick];
    get("subject").textContent = draft[0];
    get("body").textContent = draft[1];
    get("yes").href = "mailto:" + EMAIL + "?subject=" + encodeURIComponent(draft[0]) + "&body=" + encodeURIComponent(draft[1]);
    status.textContent = calm;
    document.querySelectorAll("[data-pick]").forEach(function (b) {
      b.setAttribute("aria-pressed", String(b.dataset.pick === pick));
    });
  }
  get("picks").addEventListener("click", function (e) {
    var b = e.target.closest("[data-pick]");
    if (b) show(b.dataset.pick);
  });
  get("yes").addEventListener("click", function () {
    status.textContent = "Your email app should open with the draft. If it doesn't, copy it instead.";
  });
  get("copy").addEventListener("click", function () {
    navigator.clipboard.writeText("To: " + EMAIL + "\nSubject: " + draft[0] + "\n\n" + draft[1]).then(
      function () { status.textContent = "Copied, with my email address on top."; },
      function () { status.textContent = "Copying is blocked here. My address is " + EMAIL + "."; });
  });
  get("picks").hidden = false;
  get("copy").hidden = !navigator.clipboard;
  show("try");

  // The two bars grow when they come into view.
  var speed = document.querySelector(".speed");
  if ("IntersectionObserver" in window) {
    new IntersectionObserver(function (seen, me) {
      if (seen[0].isIntersecting) { speed.classList.add("seen"); me.disconnect(); }
    }, { threshold: .3 }).observe(speed);
  } else speed.classList.add("seen");

  // A sphere of dots that comes loose at one edge. It leans toward the pointer and turns saffron near a "yes".
  var DOTS = [], COUNT = 2400;
  for (var i = 0; i < COUNT; i++) {
    var y = 1 - 2 * (i + .5) / COUNT, r = Math.sqrt(1 - y * y), a = i * 2.399963;
    DOTS.push([Math.cos(a) * r, y, Math.sin(a) * r, (i * .618034) % 1, (i * .754878) % 1]);
  }
  document.querySelectorAll("[data-sphere]").forEach(function (canvas) {
    var ctx = canvas.getContext("2d"), stage = canvas.closest("[data-stage]");
    if (!ctx) return;
    var size = 0, visible = true, frame = 0, warm = 0, warmTo = 0, leanX = 0, leanY = 0, toX = 0, toY = 0;

    function draw(ms) {
      var t = ms / 1000, half = size / 2, R = size * .33, turn = t * .09 + leanX * .5, tilt = -.38 + leanY * .35;
      var ct = Math.cos(turn), st = Math.sin(turn), cl = Math.cos(tilt), sl = Math.sin(tilt), unit = size / 620;
      ctx.clearRect(0, 0, size, size);
      ctx.fillStyle = "rgb(255," + Math.round(255 - 79 * warm) + "," + Math.round(255 - 209 * warm) + ")";
      for (var i = 0; i < COUNT; i++) {
        var d = DOTS[i], x = d[0] * ct + d[2] * st, z0 = d[2] * ct - d[0] * st;
        var y = d[1] * cl - z0 * sl, z = d[1] * sl + z0 * cl;
        var edge = Math.max(0, (x * .72 - y * .69 - .5) / .5), out = 1, fade = 1;
        if (edge > 0) {
          var life = (t * .11 + d[3]) % 1;
          out = 1 + edge * life * .62;
          x += edge * life * .22 * Math.sin(d[4] * 6.283 + t * .5);
          y += edge * life * .22 * Math.cos(d[3] * 6.283 + t * .4);
          fade = 1 - life * Math.min(1, edge * 1.6);
        }
        var depth = (z + 1) / 2, s = (.7 + depth * 1.5) * unit;
        ctx.globalAlpha = (.1 + depth * depth * .9) * fade;
        if (s < 2) ctx.fillRect(half + x * R * out - s / 2, half + y * R * out - s / 2, s, s);
        else { ctx.beginPath(); ctx.arc(half + x * R * out, half + y * R * out, s * .56, 0, 6.2832); ctx.fill(); }
      }
    }
    function tick(ms) {
      frame = 0;
      warm += (warmTo - warm) * .07; leanX += (toX - leanX) * .04; leanY += (toY - leanY) * .04;
      draw(ms);
      wake();
    }
    function wake() { if (!frame && visible && !still.matches && !document.hidden) frame = requestAnimationFrame(tick); }
    function fit() {
      size = Math.min(1600, Math.round(canvas.clientWidth * Math.min(2, devicePixelRatio || 1)));
      canvas.width = canvas.height = size;
      draw(performance.now());
    }
    function setWarm(on) { warmTo = on ? 1 : 0; if (still.matches) { warm = warmTo; draw(0); } }

    addEventListener("resize", fit);
    document.addEventListener("visibilitychange", wake);
    still.addEventListener("change", wake);
    stage.addEventListener("pointermove", function (e) { toX = e.clientX / innerWidth - .5; toY = e.clientY / innerHeight - .5; });
    stage.querySelectorAll("[data-yes]").forEach(function (b) {
      ["pointerenter", "focus"].forEach(function (n) { b.addEventListener(n, function () { setWarm(true); }); });
      ["pointerleave", "blur"].forEach(function (n) { b.addEventListener(n, function () { setWarm(false); }); });
    });
    if ("IntersectionObserver" in window) new IntersectionObserver(function (seen) { visible = seen[0].isIntersecting; wake(); }).observe(canvas);
    fit(); wake();
  });
})();
