//=============================================================================
// MenuChoice_AerugoColorDepth: the scene drawn with 8 or 16 bits per channel, and with 16-bit HQ the lighting
// computed without the original's roundings into 10-bit lightmaps (AerugoSettings.DeepColor 0, 1, 2). Our own code (MIT).
//=============================================================================
class MenuChoice_AerugoColorDepth extends MenuUIChoiceEnum;

function LoadSetting()
{
	SetValue(class'AerugoSettings'.default.DeepColor);
}

function SaveSetting()
{
	class'AerugoSettings'.default.DeepColor = int(GetValue());
	class'AerugoSettings'.static.StaticSaveConfig();
}

function ResetToDefault()
{
	SetValue(defaultValue);
	SaveSetting();
}

defaultproperties
{
	enumText(0)="8-bit"
	enumText(1)="16-bit"
	enumText(2)="16-bit HQ"
	defaultValue=2
	defaultInfoWidth=98
	defaultInfoPosX=270
	HelpText="16-bit: smooth fog and dark gradients. HQ: also lighting without colour steps on dim walls. 8-bit: as the original."
	actionText="|&Color Depth"
}
