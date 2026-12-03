//=============================================================================
// MenuChoice_AerugoVSync: vertical sync (AerugoSettings.VSync). Our own code (MIT).
//=============================================================================
class MenuChoice_AerugoVSync extends MenuUIChoiceEnum;

function LoadSetting()
{
	SetValue(class'AerugoSettings'.default.VSync);
}

function SaveSetting()
{
	class'AerugoSettings'.default.VSync = int(GetValue());
	class'AerugoSettings'.static.StaticSaveConfig();
}

function ResetToDefault()
{
	SetValue(defaultValue);
	SaveSetting();
}

defaultproperties
{
	enumText(0)="Off"
	enumText(1)="On"
	enumText(2)="Adaptive"
	enumText(3)="Fast"
	defaultValue=1
	defaultInfoWidth=98
	defaultInfoPosX=270
	HelpText="Off: least delay, may tear. On: no tearing, capped at the refresh rate. Adaptive: tears only when slower. Fast: no tearing, uncapped."
	actionText="|&Vertical Sync"
}
