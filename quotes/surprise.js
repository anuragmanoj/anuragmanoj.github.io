// Plays Kalki's one-second start animation over the quotes, then gets out of the way. The quotes are already on
// the page underneath, so a slow or broken clip never hides them. People who ask for less motion skip it.
(function () {
  "use strict";
  if (matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  var here = document.currentScript.src;
  var cover = document.createElement("div");
  var video = document.createElement("video");
  cover.id = "surprise";
  cover.setAttribute("aria-hidden", "true");
  video.muted = true;
  video.playsInline = true;
  video.preload = "auto";
  cover.append(video);

  var timer = setTimeout(done, 1500); // the longest wait for the first frame
  function done() {
    clearTimeout(timer);
    video.onplaying = video.onended = video.onerror = null;
    removeEventListener("pointerdown", done, true);
    removeEventListener("keydown", done, true);
    cover.style.pointerEvents = "none";
    cover.style.opacity = "0";
    setTimeout(function () { cover.remove(); }, 350);
  }
  video.onplaying = function () { clearTimeout(timer); timer = setTimeout(done, 1300); };
  video.onended = video.onerror = done;
  addEventListener("pointerdown", done, true);
  addEventListener("keydown", done, true);
  video.src = new URL("kalki-intro.mp4", here).href;
  document.documentElement.append(cover);
  var started = video.play();
  if (started) started.catch(done);
})();
