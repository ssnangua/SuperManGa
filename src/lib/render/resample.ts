export type ResampleKind =
  | "average"
  | "bicubic"
  | "lanczos"
  | "averageSharpWeak"
  | "averageSharpStrong";

/** Decode a canvas image source into RGBA ImageData for the resample worker. */
export async function imageToImageData(
  image: CanvasImageSource,
  width: number,
  height: number,
): Promise<ImageData> {
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  if (!ctx) throw new Error("2d context unavailable");
  // Natural-size decode must stay 1:1; default smoothing would soften sources before WASM.
  ctx.imageSmoothingEnabled = false;
  ctx.drawImage(image, 0, 0, width, height);
  return ctx.getImageData(0, 0, width, height);
}
