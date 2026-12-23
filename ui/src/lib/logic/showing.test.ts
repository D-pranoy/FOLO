import { describe, expect, it } from "vitest";

import { showing } from "./ambient";

describe("what a zone shows", () => {
  it("says why the ambient light is on", () => {
    const full = { ambient: 1, quiet_s: 2.4 };
    expect(showing(full, "off", 5).text).toBe("Showing the ambient light");
    expect(showing(full, "auto", 5, true).text).toBe("Showing the ambient light, the music is paused");
    expect(showing(full, "auto", 5).text).toBe("Showing the ambient light, quiet for 2 s");
  });

  it("counts down in Auto", () => {
    expect(showing({ ambient: 0, quiet_s: 2.4 }, "auto", 5).text).toBe("Quiet for 2 s, ambient light in 3 s");
    expect(showing({ ambient: 0, quiet_s: 2.4 }, "on", 5).text).toBe("Following the audio");
    expect(showing({ ambient: 0.5, quiet_s: 9 }, "auto", 5).state).toBe("fading");
    expect(showing(undefined, "on", 5).text).toBe("No live status for this zone");
  });
});
