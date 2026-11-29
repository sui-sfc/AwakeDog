using AwakeDog.Core.Models;

namespace AwakeDog.Core.Services;

public interface IProcessScanner
{
    IReadOnlyCollection<string> GetRunningProcessNames();

    IReadOnlyList<RunningProcessInfo> GetRunningProcesses();
}
