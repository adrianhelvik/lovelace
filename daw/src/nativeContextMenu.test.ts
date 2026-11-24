// @vitest-environment jsdom
import { afterEach, expect, it } from "vitest";
import { listenForUnclaimedContextMenu } from "./nativeContextMenu";

let stop: (() => void) | undefined;
afterEach(() => { stop?.(); stop = undefined; document.body.innerHTML = ""; });

function rightClick(el: Element): MouseEvent {
  const event = new MouseEvent("contextmenu", { bubbles: true, cancelable: true });
  el.dispatchEvent(event);
  return event;
}

it("suppresses the webview menu on a right-click nothing handled", () => {
  stop = listenForUnclaimedContextMenu(window);
  document.body.innerHTML = `<div><button>Step</button></div>`;
  expect(rightClick(document.querySelector("button")!).defaultPrevented).toBe(true);
});

it("keeps the menu in text fields, where copy and paste live", () => {
  stop = listenForUnclaimedContextMenu(window);
  document.body.innerHTML = `<input type="text" /><textarea></textarea><div contenteditable="true"><span>x</span></div><input type="range" />`;
  expect(rightClick(document.querySelector("input[type=text]")!).defaultPrevented).toBe(false);
  expect(rightClick(document.querySelector("textarea")!).defaultPrevented).toBe(false);
  expect(rightClick(document.querySelector("span")!).defaultPrevented).toBe(false);
  expect(rightClick(document.querySelector("input[type=range]")!).defaultPrevented).toBe(true);
});
