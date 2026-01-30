namespace Demo;

public interface IExampleContract
{
    string Ping();
}

public class ExampleService : IExampleContract
{
    public string Ping()
    {
        return "pong";
    }
}
