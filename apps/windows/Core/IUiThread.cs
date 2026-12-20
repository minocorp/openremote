namespace OpenRemote.Core;

public interface IUiThread
{
    void Post(Action action);
}
