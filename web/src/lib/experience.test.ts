import { describe, expect, it } from "vitest";
import { DEFAULT_EXPERIENCE, getExperience, isExperience, setExperience, subscribeExperience } from "./experience";

describe("the experience switch", () => {
  it("starts in web2 and takes only the two modes", () => {
    expect(DEFAULT_EXPERIENCE).toBe("web2");
    expect(getExperience()).toBe("web2");
    expect(isExperience("web3")).toBe(true);
    expect(isExperience("web4")).toBe(false);
    expect(isExperience(undefined)).toBe(false);
  });

  it("tells every listener when it changes, and only then", () => {
    let calls = 0;
    const stop = subscribeExperience(() => (calls += 1));
    setExperience("web3");
    expect(getExperience()).toBe("web3");
    setExperience("web3");
    expect(calls).toBe(1);
    stop();
    setExperience("web2");
    expect(calls).toBe(1);
    expect(getExperience()).toBe("web2");
  });
});
