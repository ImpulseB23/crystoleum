/**
 * Draws `video` into `canvas`, which lies over it, whenever the picture is shown at less than
 * half its size.
 *
 * The webview shrinks a video in a single step that reads four pixels for each one it shows,
 * so a 1440p clip in a small window loses most of its pixels unevenly and looks grainy. Halving
 * it step by step averages every pixel in, the way mipmaps do. A picture close to its own size
 * is left to the video element.
 */
export function smooth(canvas: HTMLCanvasElement, video: HTMLVideoElement, fit: "contain" | "cover") {
  const context = canvas.getContext("2d");
  const steps: OffscreenCanvas[] = [];
  let frame = 0;

  function draw() {
    // Measured on the video: the canvas has no size while it's hidden.
    const box = video.getBoundingClientRect();
    const width = Math.round(box.width * devicePixelRatio);
    const height = Math.round(box.height * devicePixelRatio);
    const { videoWidth, videoHeight } = video;
    if (!context || !width || !height || !videoWidth) return;

    const ratios = [width / videoWidth, height / videoHeight];
    const scale = fit === "cover" ? Math.max(...ratios) : Math.min(...ratios);
    const halvings = Math.floor(Math.log2(1 / scale));
    canvas.hidden = halvings < 1;
    if (canvas.hidden) return;

    let source: CanvasImageSource = video;
    for (let i = 0; i < halvings; i++) {
      const step = (steps[i] ??= new OffscreenCanvas(1, 1));
      const w = Math.max(1, videoWidth >> (i + 1));
      const h = Math.max(1, videoHeight >> (i + 1));
      if (step.width !== w || step.height !== h) {
        step.width = w;
        step.height = h;
      }
      step.getContext("2d")?.drawImage(source, 0, 0, w, h);
      source = step;
    }

    if (canvas.width !== width || canvas.height !== height) {
      canvas.width = width;
      canvas.height = height;
    }
    const w = videoWidth * scale;
    const h = videoHeight * scale;
    context.clearRect(0, 0, width, height);
    context.drawImage(source, (width - w) / 2, (height - h) / 2, w, h);
  }

  // Runs for every frame the video shows, also the one a seek lands on while paused.
  function onFrame() {
    draw();
    frame = video.requestVideoFrameCallback(onFrame);
  }
  frame = video.requestVideoFrameCallback(onFrame);
  const resized = new ResizeObserver(draw);
  resized.observe(video);

  return () => {
    video.cancelVideoFrameCallback(frame);
    resized.disconnect();
  };
}
