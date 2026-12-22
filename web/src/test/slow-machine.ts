import { configure } from "@testing-library/react";

// Tests often share the CPU with builds or live services, so screens can take
// longer than Testing Library's 1 s to appear. A screen that is ready sooner
// is still found at once.
configure({ asyncUtilTimeout: 10_000 });
