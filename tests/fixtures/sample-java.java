package demo;

public interface SampleContract {
    String ping();
}

public class SampleService implements SampleContract {
    @Override
    public String ping() {
        return "pong";
    }
}
