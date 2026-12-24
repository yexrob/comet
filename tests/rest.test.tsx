// Saved computers are listed and left alone until one is chosen
// (COMET_DEMO_REST).
import { expect, test } from "nsh/test";
import { open } from "./open";

const inFront = (app: Awaited<ReturnType<typeof open>>, name: string) => {
  const box = app.layout(name)!;
  return box.x >= 0 && box.x + box.width <= 390;
};

test("only the chosen computer is connected to", async () => {
  const app = await open("..", { network: "live", colorScheme: "light" });
  await app.waitFor("Mac Studio", { timeout: 10000 });
  await app.wait(2500);
  // Nobody was asked for anything: no connection, no fingerprint.
  expect(app.texts().join()).not.toContain("正在连接");
  expect(app.texts()).not.toContain("核对");
  expect(inFront(app, "Mac Studio")).toBe(true);
  await app.press("label:连接 >> nth=0");
  await app.waitFor("核对", { timeout: 20000 });
  await app.wait(500);
  await app.press("核对");
  await app.press("一致，继续");
  await app.waitFor("给结账页加上 Apple Pay", { timeout: 20000 });
  await app.wait(700);
  // The other one still rests, a page further.
  await app.press("label:电脑 MacBook Air");
  await app.wait(900);
  expect(inFront(app, "MacBook Air")).toBe(true);
  expect(inFront(app, "退款接口超时排查")).toBe(false);
  // The eye tells of all, and on which computer each is.
  await app.press("label:动态");
  await app.wait(900);
  expect(app.texts().some((t) => t.startsWith("Mac Studio · "))).toBe(true);
  // A computer in the bar leads back from there.
  await app.press("label:电脑 Mac Studio");
  await app.wait(1200);
  expect(inFront(app, "退款接口超时排查")).toBe(true);
  // It stays while a tab is open.
  await app.press("给结账页加上 Apple Pay");
  await app.waitFor("label:发消息", { timeout: 20000 });
  await app.press("label:返回");
  await app.waitFor("退款接口超时排查");
  await app.wait(700);
  expect(app.texts().join()).not.toContain("正在连接");
}, 60000);

test("a swipe goes to the next computer", async () => {
  const app = await open("..", { network: "live", colorScheme: "light", platform: "ios" });
  await app.waitFor("Mac Studio", { timeout: 10000 });
  await app.wait(700);
  await app.drag("Mac Studio", { x: -400, y: 0 });
  await app.wait(900);
  expect(inFront(app, "MacBook Air")).toBe(true);
  await app.drag("MacBook Air", { x: 400, y: 0 });
  await app.wait(900);
  expect(inFront(app, "Mac Studio")).toBe(true);
}, 60000);

test("beside a page there is room for one", async () => {
  const app = await open("..", { network: "live", colorScheme: "light", width: 1120, height: 740 });
  await app.waitFor("Mac Studio", { timeout: 10000 });
  await app.wait(700);
  const box = app.layout("label:切换电脑")!;
  expect(box.x).toBeGreaterThanOrEqual(64 + 6);
  expect(box.x + box.width).toBeLessThanOrEqual(app.layout("label:搜索")!.x - 6);
  await app.press("label:切换电脑");
  await app.chooseMenuItem("MacBook Air");
  await app.wait(900);
  const air = app.layout("MacBook Air")!;
  expect(air.x).toBeGreaterThanOrEqual(0);
  expect(air.x + air.width).toBeLessThanOrEqual(300);
  // The list can be put away, and comes back as it was.
  await app.press("label:收起侧栏");
  await app.wait(400);
  expect(app.shows("label:切换电脑")).toBe(false);
  expect(app.layout("还没有连接电脑")!.x).toBeLessThan(560);
  await app.keyboard.press("cmd+ctrl+s");
  await app.wait(400);
  expect(app.shows("label:切换电脑")).toBe(true);
  expect(Math.round(app.layout("MacBook Air")!.x)).toBe(Math.round(air.x));
}, 60000);

// One alone has the page (COMET_DEMO_REST=one).
test("one alone", async () => {
  const app = await open("..", { network: "live", colorScheme: "light" });
  await app.waitFor("Mac Studio", { timeout: 10000 });
  await app.wait(700);
  // Its button lies in the middle, and its menu is there.
  const button = app.layout("label:连接")!;
  expect(Math.round(button.x + button.width / 2)).toBe(195);
  expect(button.width).toBe(280);
  await app.press("label:电脑菜单");
  await app.chooseMenuItem("连接");
  // What stands in the way is said in the same place.
  await app.waitFor("第一次连接，需要核对指纹", { timeout: 20000 });
  await app.wait(500);
  await app.press("label:核对");
  await app.press("一致，继续");
  await app.waitFor("给结账页加上 Apple Pay", { timeout: 20000 });
  expect(app.texts()).not.toContain("添加电脑");
}, 60000);
