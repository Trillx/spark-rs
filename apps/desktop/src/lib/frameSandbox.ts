import { isScriptUrl } from "./links";
import { IS_LINUX } from "./shortcuts";

/**
 * The sandbox of the frames that show HTML from elsewhere: emails, and the body and signature
 * being written. Nothing in that HTML runs: the frame's CSP allows no scripts, nor does the app's
 * own, which the frame takes on; and on Windows the sandbox doesn't either. WebKitGTK, the web view
 * on Linux, holds back this side's listeners too in a frame without `allow-scripts`, and with them
 * its link clicks and everything that's typed. So there the CSPs keep scripts out, `disarm` takes
 * them out of received mail, and `holdFrames` keeps a frame from going anywhere else.
 */
export const FRAME_SANDBOX = IS_LINUX ? "allow-same-origin allow-scripts" : "allow-same-origin";

/**
 * On Linux, keeps this window's frames to the documents it writes for them. The app's CSP lets a
 * frame load the app's own pages, whose scripts would run in one that allows scripts.
 */
export function holdFrames() {
  if (!IS_LINUX) return;
  const policy = document.createElement("meta");
  policy.httpEquiv = "Content-Security-Policy";
  policy.content = "frame-src 'none'";
  document.head.append(policy);
}

/**
 * On Linux, takes out of a parsed email what a sandbox without `allow-scripts` would have kept
 * quiet (its <script> tags are gone already): event handlers, script links, and what starts or
 * takes the focus by itself. <noscript> gives way to what's in it: a frame that allows scripts
 * wouldn't show that, and would read it differently than it was parsed here. So would it a
 * <template> that makes a shadow root, which goes; other ones never show anything.
 */
export function disarm(doc: Document) {
  if (!IS_LINUX) return;
  for (const el of doc.querySelectorAll("template")) el.remove();
  for (const el of doc.querySelectorAll("noscript")) el.replaceWith(...el.childNodes);
  for (const el of doc.querySelectorAll("*")) {
    for (const { name, value } of [...el.attributes]) {
      if (/^on|^auto(?:focus|play)$/i.test(name) || isScriptUrl(value)) el.removeAttribute(name);
    }
  }
}
