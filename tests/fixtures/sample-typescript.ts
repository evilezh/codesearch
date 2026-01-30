interface SampleWidgetProps {
  id: string;
}

type SampleResult = {
  ok: boolean;
};

enum SampleMode {
  Off = "off",
  On = "on",
}

abstract class SampleBase {
  abstract run(): void;
}
