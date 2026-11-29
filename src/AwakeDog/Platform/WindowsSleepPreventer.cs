using System.Collections.Concurrent;
using System.Runtime.InteropServices;
using AwakeDog.Core.Services;

namespace AwakeDog.Platform;

/// <summary>
/// Manages Windows sleep prevention via Win32 SetThreadExecutionState on a dedicated
/// worker thread so ES_CONTINUOUS thread affinity is strictly preserved.
/// </summary>
public sealed class WindowsSleepPreventer : ISleepPreventer
{
    private const uint EsContinuous = 0x80000000;
    private const uint EsSystemRequired = 0x00000001;
    private const uint EsDisplayRequired = 0x00000002;

    private readonly BlockingCollection<(bool System, bool Display)> _queue = new();
    private readonly Thread _workerThread;
    private readonly object _stateLock = new();
    private bool _isPreventingSleep;
    private bool _isPreventingDisplaySleep;
    private bool _disposed;

    public bool IsPreventingSleep
    {
        get
        {
            lock (_stateLock)
            {
                return _isPreventingSleep;
            }
        }
    }

    public bool IsPreventingDisplaySleep
    {
        get
        {
            lock (_stateLock)
            {
                return _isPreventingDisplaySleep;
            }
        }
    }

    public WindowsSleepPreventer()
    {
        _workerThread = new Thread(WorkerLoop)
        {
            Name = "AwakeDog.ExecutionStateWorker",
            IsBackground = true,
        };
        _workerThread.Start();
    }

    public void SetSleepPrevention(bool preventSystemSleep, bool preventDisplaySleep)
    {
        var effectiveDisplay = preventSystemSleep && preventDisplaySleep;

        lock (_stateLock)
        {
            if (_disposed)
            {
                return;
            }

            _isPreventingSleep = preventSystemSleep;
            _isPreventingDisplaySleep = effectiveDisplay;
        }

        try
        {
            _queue.Add((preventSystemSleep, effectiveDisplay));
        }
        catch (InvalidOperationException)
        {
            // Queue already completed during disposal.
        }
    }

    private void WorkerLoop()
    {
        try
        {
            foreach (var (preventSystem, preventDisplay) in _queue.GetConsumingEnumerable())
            {
                ApplyExecutionState(preventSystem, preventDisplay);
            }
        }
        finally
        {
            // Always release sleep prevention on the owning thread before exit.
            ApplyExecutionState(false, false);
        }
    }

    private static void ApplyExecutionState(bool preventSystem, bool preventDisplay)
    {
        if (!OperatingSystem.IsWindows())
        {
            return;
        }

        var flags = EsContinuous;
        if (preventSystem)
        {
            flags |= EsSystemRequired;
            if (preventDisplay)
            {
                flags |= EsDisplayRequired;
            }
        }

        _ = SetThreadExecutionState(flags);
    }

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern uint SetThreadExecutionState(uint esFlags);

    public void Dispose()
    {
        lock (_stateLock)
        {
            if (_disposed)
            {
                return;
            }

            _disposed = true;
            _isPreventingSleep = false;
            _isPreventingDisplaySleep = false;
        }

        try
        {
            _queue.Add((false, false));
        }
        catch (InvalidOperationException)
        {
            // Already completed.
        }

        _queue.CompleteAdding();
        _workerThread.Join(TimeSpan.FromSeconds(2));
        _queue.Dispose();
    }
}
