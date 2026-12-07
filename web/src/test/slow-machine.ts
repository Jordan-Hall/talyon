import { configure } from "@testing-library/react";

// A build server shares its CPU with live services, so screens can take longer
// than Testing Library's 1 s to appear. WEB_TEST_SLOW stretches only that wait.
if (process.env.WEB_TEST_SLOW) configure({ asyncUtilTimeout: 10_000 });
