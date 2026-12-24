// A window that changes its size: what stands at its top moves with it and
// is not made anew.
import { expect, test } from "nsh/test";
import { open } from "./open";

test("the buttons of a tab keep their places, light", async () => {
  const app = await open("..", { network: "live", colorScheme: "light", width: 640, height: 780 });
  await app.waitFor("核对", { timeout: 20000 });
  await app.wait(500);
  await app.press("核对");
  await app.press("一致，继续");
  await app.waitFor("换按钮样式", { timeout: 20000 });
  await app.wait(500);
  await app.press("换按钮样式");
  await app.waitFor("Opus 5.6", { timeout: 10000 });
  await app.wait(1200);
  await app.press("Opus 5.6");
  await app.waitFor("label:换模型", { timeout: 3000 });
  const more = () => app.layout("label:更多"), talk = () => app.layout("label:看终端");
  expect(more()!.x - talk()!.x).toBe(45);
  for (const width of [660, 700, 760, 720, 640, 560]) {
    await app.setViewport(width, 780 - (width - 640) / 2);
    expect(more()!.x - talk()!.x).toBe(45);
    expect(width - more()!.x - more()!.width).toBe(16);
    // What was unfolded stays so.
    expect(app.count("label:换模型")).toBe(1);
  }
}, 60000);
