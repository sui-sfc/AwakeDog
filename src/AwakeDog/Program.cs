using AwakeDog.UI;

namespace AwakeDog;

internal static class Program
{
    private const string SingleInstanceMutexName = @"Local\AwakeDog_SingleInstance_Mutex";
    private const string ShowWindowEventName = @"Local\AwakeDog_ShowWindow_Event";

    [STAThread]
    private static void Main(string[] args)
    {
        using var mutex = new Mutex(initiallyOwned: true, SingleInstanceMutexName, out var createdNew);
        if (!createdNew)
        {
            TrySignalExistingInstance();
            return;
        }

        using var showWindowEvent = new EventWaitHandle(
            initialState: false,
            mode: EventResetMode.AutoReset,
            name: ShowWindowEventName);

        var startMinimized = args.Any(a =>
            string.Equals(a, "--minimized", StringComparison.OrdinalIgnoreCase)
            || string.Equals(a, "-m", StringComparison.OrdinalIgnoreCase));

        ApplicationConfiguration.Initialize();

        using var context = new TrayApplicationContext(startMinimized, showWindowEvent);
        Application.Run(context);
    }

    private static void TrySignalExistingInstance()
    {
        try
        {
            using var existingEvent = EventWaitHandle.OpenExisting(ShowWindowEventName);
            existingEvent.Set();
        }
        catch
        {
            // Existing instance may still be starting up or shutting down.
        }
    }
}
