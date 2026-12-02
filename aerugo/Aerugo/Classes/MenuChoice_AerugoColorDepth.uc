//=============================================================================
// MenuChoice_AerugoColorDepth: Color Precision (AerugoSettings.DeepColor). Original: the scene in 8 bits per channel
// and the engine's 7-bit lightmaps, as the game drew. Modern: the scene in 10 bits per channel, dithered when shown,
// and the lighting without the engine's roundings in 10-bit lightmaps. A stored 2 (1.0.1's "16-bit HQ") counts as
// Modern. Our own code (MIT).
//=============================================================================
class MenuChoice_AerugoColorDepth extends MenuUIChoiceEnum;

function LoadSetting()
{
	SetValue(Min(class'AerugoSettings'.default.DeepColor, 1));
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
	enumText(0)="Original"
	enumText(1)="Modern"
	defaultValue=1
	defaultInfoWidth=98
	defaultInfoPosX=270
	HelpText="Modern: 10 bits per channel for the scene and its lighting, no banding or colour steps in dark areas. Original: as the game drew."
	actionText="|&Color Precision"
}
