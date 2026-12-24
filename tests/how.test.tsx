// How the agent works: a row under the line one types in, and what unfolds over it.
import { expect, test } from "nsh/test";
import { open } from "./open";

for (const colorScheme of ["light", "dark"] as const) {
  test(`its model, how long it thinks and what it may do, ${colorScheme}`, async () => {
    const app = await open("..", { network: "live", colorScheme, width: 375, height: 812 });
    const shot = (name: string) => app.screenshot(`.nsh/shots/${name}-${colorScheme}.png`);
    await app.waitFor("核对", { timeout: 20000 });
    await app.wait(500);
    await app.press("核对");
    await app.press("一致，继续");
    await app.waitFor("换按钮样式", { timeout: 20000 });
    await app.wait(500);
    await app.press("换按钮样式");
    await app.waitFor("Opus 5.6", { timeout: 10000 });
    await app.wait(600);
    await shot("how");
    const row = "label:运行方式：Opus 5.6，思考等级中，全部允许，上下文 308K";
    expect(app.count(row)).toBe(1);
    expect(app.texts()).toContain("308K");
    // It works, so it can be stopped; with words there, sent to as well.
    expect(app.count("label:停止")).toBe(1);
    expect(app.count("label:发送")).toBe(0);
    await app.type("label:发消息", "也看一下深色");
    await app.waitFor("label:发送", { timeout: 3000 });
    expect(app.count("label:停止")).toBe(1);
    expect(app.texts()).not.toContain("308K");
    await shot("how-both");
    // On a narrow phone nothing is squeezed or lies on something else.
    const [ways, stop, send] = [app.layout(row), app.layout("label:停止"), app.layout("label:发送")];
    for (const b of [stop, send]) expect([b.width, b.height]).toEqual([44, 44]);
    const word = app.layout("全部允许");
    expect(word.x + word.width <= stop.x).toBe(true);
    expect(stop.x + stop.width <= send.x).toBe(true);
    // It unfolds over the words, and what was typed stays.
    await app.press(row);
    await app.waitFor("label:思考等级 中", { timeout: 3000 });
    await app.wait(500);
    await shot("how-open");
    expect(app.texts()).toContain("上下文已用 308K");
    expect(app.texts()).toContain("权限：全部允许");
    expect(app.layout("label:思考等级 中").y < app.layout("label:发消息").y).toBe(true);
    // The knob goes from step to step, and says so under the finger.
    await app.dragAndHold("label:思考等级 中", { x: 250 });
    await app.waitFor("Opus 5.6 · 用量最多", { timeout: 3000 });
    await app.wait(500);
    await shot("how-most");
    await app.drop();
    // This agent does nothing about it: the knob goes back, and it is said.
    await app.waitFor("没有换成，去终端看看", { timeout: 15000 });
    await app.waitFor("label:思考等级 中", { timeout: 3000 });
    // The models are a list in the same place.
    await app.press("label:换模型");
    await app.waitFor("label:模型 Opus，已选", { timeout: 8000 });
    await app.wait(500);
    await shot("how-models");
    await app.press("label:取消");
    await app.waitFor("label:压缩对话", { timeout: 3000 });
    // It is asked once more, and not done while the agent works.
    await app.press("label:压缩对话");
    await app.waitFor("把前面的对话压缩成摘要？细节可能会丢。", { timeout: 3000 });
    await app.wait(500);
    await app.press("label:取消");
    await app.waitFor("label:压缩对话", { timeout: 3000 });
    await app.press("label:压缩对话");
    await app.wait(500);
    await app.press("label:确认压缩");
    await app.waitFor("等它停下来再压缩", { timeout: 3000 });
    await app.press("label:收起设置");
    expect(app.count("label:换模型")).toBe(0);
  }, 60000);
}
