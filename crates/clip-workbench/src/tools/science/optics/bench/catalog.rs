//! Visible-range Sellmeier data from the CC0 RefractiveIndex.INFO database and
//! multi-foundry Schott/OHARA/CDGM catalog entries adapted from
//! `AlexCri5an/optics-lab` (`crates/optics-glass/data/optical_glasses.json`)
//! and Birch & Downs (1993) Edlén thermal/air formulation, licensed under
//! MIT OR Apache-2.0. Layouts store legacy IDs `0..149` at stable indices.
use crate::tools::{science::accent, view};
use egui::{Color32, Pos2, Rect, Sense, Ui, vec2};
use serde::Deserialize;
use std::sync::LazyLock;
pub(super) const CUSTOM: usize = 4;
pub(super) const AGED: usize = 3;
#[rustfmt::skip]
static BASE_GLASSES: &[(&str, [f64;6])] = &[
    ("N-BK7", [1.03961212, 0.00600069867, 0.231792344, 0.0200179144, 1.01046945, 103.560653]),
    ("N-SF11", [1.73759695, 0.013188707, 0.313747346, 0.0623068142, 1.89878101, 155.23629]),
    ("Fused silica", [0.6961663, 0.00467914825849, 0.4079426, 0.013512063073959999, 0.8974794, 97.93400253792099]),
    ("Aged thoriated · model", [0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("Custom", [0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("BAFN6", [1.36719201, 0.00882820704, 0.10907994, 0.0438731646, 1.02108011, 113.58602]),
    ("BK7G18", [1.26538542, 0.00813104078, 0.0144191073, 0.0543303226, 1.00323028, 102.821166]),
    ("F2", [1.34533359, 0.00997743871, 0.209073176, 0.0470450767, 0.937357162, 111.886764]),
    ("F2HT", [1.34533359, 0.00997743871, 0.209073176, 0.0470450767, 0.937357162, 111.886764]),
    ("F5", [1.3104463, 0.00958633048, 0.19603426, 0.0457627627, 0.96612977, 115.011883]),
    ("FK3", [0.973346627, 0.00640795469, 0.146642231, 0.020565293, 0.679304225, 80.4965389]),
    ("FK5HTi", [0.90936218, 0.0052014247, 0.279077054, 0.0158938446, 0.891813298, 95.9109448]),
    ("K10", [1.15687082, 0.00809424251, 0.0642625444, 0.0386051284, 0.872376139, 104.74773]),
    ("K5G20", [1.14094396, 0.00694945478, 0.14500119, 0.0310574444, 37.4705786, 4536.25624]),
    ("K7", [1.1273555, 0.00720341707, 0.124412303, 0.0269835916, 0.827100531, 100.384588]),
    ("KZFS12", [1.55624873, 0.0102012744, 0.239769276, 0.0469277969, 0.947887658, 69.8370722]),
    ("KZFSN4", [1.37994218, 0.00891159699, 0.168496708, 0.040533407, 0.874885726, 69.6628237]),
    ("LAFN7", [1.66842615, 0.0103159999, 0.298512803, 0.0469216348, 1.0774376, 82.5078509]),
    ("LAK9G15", [1.28773667, 0.0055754192, 0.518244853, 0.0223679524, 26.1756109, 1892.2533]),
    ("LAKL12", [1.28115389, 0.00636439821, 0.482607607, 0.0213764262, 1.16553538, 93.2771532]),
    ("LASF35", [2.45505861, 0.0135670404, 0.453006077, 0.054580302, 2.3851308, 167.904715]),
    ("LASFN9", [1.97888194, 0.0118537266, 0.320435298, 0.052738177, 1.92900751, 166.25654]),
    ("LF5", [1.28035628, 0.00929854416, 0.163505973, 0.0449135769, 0.893930112, 110.493685]),
    ("LF5G15", [1.28887331, 0.0092001566, 0.162818811, 0.0456954308, 10.5579792, 1275.44015]),
    ("LF5HTi", [1.28552924, 0.0093988626, 0.158357622, 0.0452566659, 0.892175122, 110.544829]),
    ("LLF1", [1.21640125, 0.00857807248, 0.13366454, 0.0420143003, 0.883399468, 107.59306]),
    ("LLF1HTi", [1.22510445, 0.00870432098, 0.125155671, 0.0427325235, 0.892236751, 108.049968]),
    ("N-BAF10", [1.5851495, 0.00926681282, 0.143559385, 0.0424489805, 1.08521269, 105.613573]),
    ("N-BAF3", [1.34859634, 0.00871492932, 0.10764424, 0.0478406436, 1.13207084, 112.936116]),
    ("N-BAF4", [1.42056328, 0.00942015382, 0.102721269, 0.0531087291, 1.14380976, 110.278856]),
    ("N-BAF51", [1.51503623, 0.00942734715, 0.153621958, 0.04308265, 1.15427909, 124.889868]),
    ("N-BAF52", [1.43903433, 0.00907800128, 0.0967046052, 0.050821208, 1.09875818, 105.691856]),
    ("N-BAK1", [1.12365662, 0.00644742752, 0.309276848, 0.0222284402, 0.881511957, 107.297751]),
    ("N-BAK2", [1.01662154, 0.00592383763, 0.319903051, 0.0203828415, 0.937232995, 113.118417]),
    ("N-BAK4", [1.28834642, 0.00779980626, 0.132817724, 0.0315631177, 0.945395373, 105.965875]),
    ("N-BAK4HT", [1.28834642, 0.00779980626, 0.132817724, 0.0315631177, 0.945395373, 105.965875]),
    ("N-BALF4", [1.31004128, 0.0079659645, 0.142038259, 0.0330672072, 0.964929351, 109.19732]),
    ("N-BALF5", [1.28385965, 0.00825815975, 0.0719300942, 0.0441920027, 1.05048927, 107.097324]),
    ("N-BASF2", [1.53652081, 0.0108435729, 0.156971102, 0.0562278762, 1.30196815, 131.3397]),
    ("N-BASF64", [1.65554268, 0.0104485644, 0.17131977, 0.0499394756, 1.33664448, 118.961472]),
    ("N-BK10", [0.888308131, 0.00516900822, 0.328964475, 0.0161190045, 0.984610769, 99.7575331]),
    ("N-BK7HT", [1.03961212, 0.00600069867, 0.231792344, 0.0200179144, 1.01046945, 103.560653]),
    ("N-BK7HTi", [1.03961212, 0.00600069867, 0.231792344, 0.0200179144, 1.01046945, 103.560653]),
    ("N-F2", [1.39757037, 0.00995906143, 0.159201403, 0.0546931752, 1.2686543, 119.248346]),
    ("N-FK5", [0.844309338, 0.00475111955, 0.344147824, 0.0149814849, 0.910790213, 97.8600293]),
    ("N-FK51", [0.971247817, 0.00472301995, 0.216901417, 0.0153575612, 0.904651666, 168.68133]),
    ("N-FK51A", [0.971247817, 0.00472301995, 0.216901417, 0.0153575612, 0.904651666, 168.68133]),
    ("N-FK58", [0.738042712, 0.00339065607, 0.363371967, 0.0117551189, 0.989296264, 212.842145]),
    ("N-K5", [1.08511833, 0.00661099503, 0.199562005, 0.024110866, 0.930511663, 111.982777]),
    ("N-KF9", [1.19286778, 0.00839154696, 0.0893346571, 0.0404010786, 0.920819805, 112.572446]),
    ("N-KZFS11", [1.3322245, 0.0084029848, 0.28924161, 0.034423972, 1.15161734, 88.4310532]),
    ("N-KZFS2", [1.23697554, 0.00747170505, 0.153569376, 0.0308053556, 0.903976272, 70.1731084]),
    ("N-KZFS4", [1.35055424, 0.0087628207, 0.197575506, 0.0371767201, 1.09962992, 90.3866994]),
    ("N-KZFS4HT", [1.35055424, 0.0087628207, 0.197575506, 0.0371767201, 1.09962992, 90.3866994]),
    ("N-KZFS5", [1.47460789, 0.00986143816, 0.193584488, 0.0445477583, 1.26589974, 106.436258]),
    ("N-KZFS8", [1.62693651, 0.010880863, 0.24369876, 0.0494207753, 1.62007141, 131.009163]),
    ("N-LAF2", [1.80984227, 0.0101711622, 0.15729555, 0.0442431765, 1.0930037, 100.687748]),
    ("N-LAF21", [1.87134529, 0.0093332228, 0.25078301, 0.0345637762, 1.22048639, 83.2404866]),
    ("N-LAF3", [1.73155854, 0.00953833914, 0.150874455, 0.0407887211, 1.06586596, 98.0758545]),
    ("N-LAF32", [1.91731106, 0.00978600358, 0.224019825, 0.0386141473, 1.22087075, 84.6431265]),
    ("N-LAF33", [1.79653417, 0.00927313493, 0.311577903, 0.0358201181, 1.15981863, 87.3448712]),
    ("N-LAF34", [1.75836958, 0.00872810026, 0.313537785, 0.0293020832, 1.18925231, 85.1780644]),
    ("N-LAF35", [1.51697436, 0.00750943203, 0.455875464, 0.0260046715, 1.07469242, 80.5945159]),
    ("N-LAF36", [1.85744228, 0.00982397191, 0.294098729, 0.0384309138, 1.16615417, 89.3984634]),
    ("N-LAF7", [1.74028764, 0.010792558, 0.226710554, 0.0538626639, 1.32525548, 106.268665]),
    ("N-LAK10", [1.72878017, 0.00886014635, 0.169257825, 0.0363416509, 1.19386956, 82.9009069]),
    ("N-LAK12", [1.17365704, 0.00577031797, 0.588992398, 0.0200401678, 0.978014394, 95.4873482]),
    ("N-LAK14", [1.50781212, 0.00746098727, 0.318866829, 0.0242024834, 1.14287213, 80.9565165]),
    ("N-LAK21", [1.22718116, 0.00602075682, 0.420783743, 0.0196862889, 1.01284843, 88.4370099]),
    ("N-LAK22", [1.14229781, 0.00585778594, 0.535138441, 0.0198546147, 1.04088385, 100.834017]),
    ("N-LAK33A", [1.44116999, 0.00680933877, 0.571749501, 0.0222291824, 1.16605226, 80.9379555]),
    ("N-LAK33B", [1.42288601, 0.00670283452, 0.593661336, 0.021941621, 1.1613526, 80.7407701]),
    ("N-LAK34", [1.26661442, 0.00589278062, 0.665919318, 0.0197509041, 1.1249612, 78.8894174]),
    ("N-LAK7", [1.23679889, 0.00610105538, 0.445051837, 0.0201388334, 1.01745888, 90.638038]),
    ("N-LAK8", [1.33183167, 0.00620023871, 0.546623206, 0.0216465439, 1.19084015, 82.5827736]),
    ("N-LAK9", [1.46231905, 0.00724270156, 0.344399589, 0.0243353131, 1.15508372, 85.4686868]),
    ("N-LASF31", [1.71317198, 0.00819172228, 0.718575109, 0.0297801704, 1.7233247, 138.461313]),
    ("N-LASF31A", [1.96485075, 0.00982060155, 0.475231259, 0.0344713438, 1.48360109, 110.739863]),
    ("N-LASF40", [1.98550331, 0.010958331, 0.274057042, 0.0474551603, 1.28945661, 96.9085286]),
    ("N-LASF41", [1.86348331, 0.00910368219, 0.413307255, 0.0339247268, 1.35784815, 93.3580595]),
    ("N-LASF43", [1.93502827, 0.0104001413, 0.23662935, 0.0447505292, 1.26291344, 87.437569]),
    ("N-LASF44", [1.78897105, 0.00872506277, 0.38675867, 0.0308085023, 1.30506243, 92.7743824]),
    ("N-LASF45", [1.87140198, 0.011217192, 0.267777879, 0.0505134972, 1.73030008, 147.106505]),
    ("N-LASF45HT", [1.87140198, 0.011217192, 0.267777879, 0.0505134972, 1.73030008, 147.106505]),
    ("N-LASF46", [2.18073678, 0.0125642118, 0.298978656, 0.056469999, 1.62190046, 105.662819]),
    ("N-LASF46A", [2.16701566, 0.0123595524, 0.319812761, 0.0560610282, 1.66004486, 107.047718]),
    ("N-LASF46B", [2.17988922, 0.0125805384, 0.306495184, 0.0567191367, 1.56882437, 105.316538]),
    ("N-LASF9", [2.00029547, 0.0121426017, 0.298926886, 0.0538736236, 1.80691843, 156.530829]),
    ("N-LASF9HT", [2.00029547, 0.0121426017, 0.298926886, 0.0538736236, 1.80691843, 156.530829]),
    ("N-PK51", [1.15610775, 0.00585597402, 0.153229344, 0.0194072416, 0.785618966, 140.537046]),
    ("N-PK52A", [1.029607, 0.00516800155, 0.1880506, 0.0166658798, 0.736488165, 138.964129]),
    ("N-PSK3", [0.88727211, 0.00469824067, 0.489592425, 0.0161818463, 1.04865296, 104.374975]),
    ("N-PSK53", [1.3434087, 0.00675074317, 0.241417935, 0.0219910513, 0.952896897, 103.551457]),
    ("N-PSK53A", [1.38121836, 0.00706416337, 0.196745645, 0.0233251345, 0.886089205, 97.4847345]),
    ("N-SF1", [1.60865158, 0.0119654879, 0.237725916, 0.0590589722, 1.51530653, 135.521676]),
    ("N-SF10", [1.62153902, 0.0122241457, 0.256287842, 0.0595736775, 1.64447552, 147.468793]),
    ("N-SF14", [1.69022361, 0.0130512113, 0.288870052, 0.061369188, 1.7045187, 149.517689]),
    ("N-SF15", [1.57055634, 0.0116507014, 0.218987094, 0.0597856897, 1.50824017, 132.709339]),
    ("N-SF19", [1.52005444, 0.01096144, 0.17573947, 0.0593248486, 1.43623424, 126.795151]),
    ("N-SF2", [1.47343127, 0.0109019098, 0.163681849, 0.0585683687, 1.36920899, 127.404933]),
    ("N-SF4", [1.67780282, 0.012679345, 0.282849893, 0.0602038419, 1.63539276, 145.760496]),
    ("N-SF5", [1.52481889, 0.011254756, 0.187085527, 0.0588995392, 1.42729015, 129.141675]),
    ("N-SF56", [1.73562085, 0.0129624742, 0.317487012, 0.0612884288, 1.95398203, 161.559441]),
    ("N-SF57", [1.87543831, 0.0141749518, 0.37375749, 0.0640509927, 2.30001797, 177.389795]),
    ("N-SF57HT", [1.87543831, 0.0141749518, 0.37375749, 0.0640509927, 2.30001797, 177.389795]),
    ("N-SF57HTultra", [1.87543831, 0.0141749518, 0.37375749, 0.0640509927, 2.30001797, 177.389795]),
    ("N-SF6", [1.77931763, 0.0133714182, 0.338149866, 0.0617533621, 2.08734474, 174.01759]),
    ("N-SF64", [1.59163762, 0.0118623434, 0.219908428, 0.0594585499, 1.46929315, 133.310762]),
    ("N-SF6HT", [1.77931763, 0.0133714182, 0.338149866, 0.0617533621, 2.08734474, 174.01759]),
    ("N-SF6HTultra", [1.77931763, 0.0133714182, 0.338149866, 0.0617533621, 2.08734474, 174.01759]),
    ("N-SF8", [1.55075812, 0.0114338344, 0.209816918, 0.0582725652, 1.46205491, 133.24165]),
    ("N-SK10", [1.34972093, 0.00736272269, 0.238587973, 0.0253765327, 0.9667336, 103.502909]),
    ("N-SK11", [1.17963631, 0.00680282081, 0.229817295, 0.0219737205, 0.935789652, 101.513232]),
    ("N-SK14", [0.936155374, 0.00461716525, 0.594052018, 0.016885927, 1.04374583, 103.736265]),
    ("N-SK15", [1.30417786, 0.00695051276, 0.28584116, 0.0232023703, 0.974781572, 99.016884]),
    ("N-SK16", [1.34317774, 0.00704687339, 0.241144399, 0.0229005, 0.994317969, 92.7508526]),
    ("N-SK2", [1.28189012, 0.0072719164, 0.257738258, 0.0242823527, 0.96818604, 110.377773]),
    ("N-SK2HT", [1.28189012, 0.0072719164, 0.257738258, 0.0242823527, 0.96818604, 110.377773]),
    ("N-SK4", [1.32993741, 0.00716874107, 0.228542996, 0.0246455892, 0.988465211, 100.886364]),
    ("N-SK5", [0.991463823, 0.00522730467, 0.495982121, 0.0172733646, 0.987393925, 98.3594579]),
    ("N-SSK2", [1.4306027, 0.00823982975, 0.153150554, 0.0333736841, 1.01390904, 106.870822]),
    ("N-SSK5", [1.59222659, 0.00920284626, 0.103520774, 0.0423530072, 1.05174016, 106.927374]),
    ("N-SSK8", [1.44857867, 0.00869310149, 0.117965926, 0.0421566593, 1.06937528, 111.300666]),
    ("N-ZK7", [1.07715032, 0.00676601657, 0.168079109, 0.0230642817, 0.851889892, 89.0498778]),
    ("N-ZK7A", [1.07509891, 0.00676601657, 0.168895044, 0.0230642817, 0.860503983, 89.0498778]),
    ("P-BK7", [1.18318503, 0.00722141956, 0.0871756426, 0.0268216805, 1.03133701, 101.702362]),
    ("P-LAF37", [1.76003244, 0.00938006396, 0.248286745, 0.0360537464, 1.15935122, 86.4324693]),
    ("P-LAK35", [1.3932426, 0.00715959695, 0.418882766, 0.0233637446, 1.043807, 88.3284426]),
    ("P-LASF47", [1.85543101, 0.0100328203, 0.315854649, 0.0387095168, 1.28561839, 94.5421507]),
    ("P-LASF50", [1.84910553, 0.00999234757, 0.329828674, 0.0387437988, 1.30400901, 95.8967681]),
    ("P-LASF51", [1.84568806, 0.00988495571, 0.3390016, 0.0378097402, 1.32418921, 97.841543]),
    ("P-PK53", [0.960316767, 0.00531032986, 0.340437227, 0.0175073434, 0.777865595, 106.87533]),
    ("P-SF69", [1.62594647, 0.0121696677, 0.235927609, 0.0600710405, 1.67434623, 145.651908]),
    ("P-SF8", [1.55370411, 0.011658267, 0.206332561, 0.0582087757, 1.39708831, 130.748028]),
    ("P-SK57", [1.31053414, 0.00740877235, 0.169376189, 0.0254563489, 1.10987714, 107.751087]),
    ("P-SK57Q1", [1.30536483, 0.00736408831, 0.171434328, 0.0255786047, 1.10117219, 106.72606]),
    ("P-SK58A", [1.3167841, 0.00720717498, 0.171154756, 0.0245659595, 1.12501473, 102.739728]),
    ("P-SK60", [1.40790442, 0.00784382378, 0.143381417, 0.0287769365, 1.16513947, 105.373397]),
    ("SF1", [1.55912923, 0.0121481001, 0.284246288, 0.0534549042, 0.968842926, 112.174809]),
    ("SF10", [1.61625977, 0.0127534559, 0.259229334, 0.0581983954, 1.07762317, 116.60768]),
    ("SF15", [1.53925927, 0.0119307961, 0.247620926, 0.0556077536, 1.03816409, 116.416747]),
    ("SF2", [1.40301821, 0.0105795466, 0.231767504, 0.0493226978, 0.939056586, 112.405955]),
    ("SF4", [1.61957826, 0.0125502104, 0.339493189, 0.0544559822, 1.02566931, 117.652222]),
    ("SF5", [1.46141885, 0.0111826126, 0.247713019, 0.0508594669, 0.949995832, 112.041888]),
    ("SF56A", [1.70579259, 0.0133874699, 0.344223052, 0.0579561608, 1.09601828, 121.616024]),
    ("SF57", [1.81651371, 0.0143704198, 0.428893641, 0.0592801172, 1.07186278, 121.419942]),
    ("SF57HTultra", [1.81651371, 0.0143704198, 0.428893641, 0.0592801172, 1.07186278, 121.419942]),
    ("SF6", [1.72448482, 0.0134871947, 0.390104889, 0.0569318095, 1.04572858, 118.557185]),
    ("SFL6", [1.78922056, 0.0135163537, 0.328427448, 0.0622729599, 2.01639441, 168.014713]),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Foundry {
    All,
    Schott,
    Ohara,
    Cdgm,
}

impl Foundry {
    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Schott => "Schott",
            Self::Ohara => "OHARA",
            Self::Cdgm => "CDGM",
        }
    }

    fn matches(self, foundry: &str) -> bool {
        match self {
            Self::All => true,
            Self::Schott => foundry == "SCHOTT",
            Self::Ohara => foundry == "OHARA",
            Self::Cdgm => foundry == "CDGM",
        }
    }
}

struct GlassEntry {
    name: &'static str,
    foundry: &'static str,
    coeffs: [f64; 6],
}

static ALL_GLASSES: LazyLock<Vec<GlassEntry>> = LazyLock::new(|| {
    let mut list: Vec<GlassEntry> = BASE_GLASSES
        .iter()
        .enumerate()
        .map(|(i, &(name, coeffs))| GlassEntry {
            name,
            foundry: if matches!(i, AGED | CUSTOM) {
                "Model"
            } else {
                "SCHOTT"
            },
            coeffs,
        })
        .collect();
    #[derive(Deserialize)]
    struct ExtraEntry(String, String, [f64; 6]);
    let extra: Vec<ExtraEntry> = serde_json::from_str(include_str!("catalog_extra.json"))
        .expect("valid bundled catalog_extra.json");
    for ExtraEntry(name, foundry, coeffs) in extra {
        let name: &'static str = Box::leak(name.into_boxed_str());
        let foundry: &'static str = match foundry.as_str() {
            "SCHOTT" => "SCHOTT",
            "OHARA" => "OHARA",
            "CDGM" => "CDGM",
            _ => "Other",
        };
        list.push(GlassEntry {
            name,
            foundry,
            coeffs,
        });
    }
    list
});

pub(super) fn len() -> usize {
    ALL_GLASSES.len()
}

pub(super) fn name(glass: usize) -> &'static str {
    ALL_GLASSES.get(glass).map_or("Unknown", |g| g.name)
}

pub(super) fn foundry(glass: usize) -> &'static str {
    ALL_GLASSES.get(glass).map_or("Other", |g| g.foundry)
}

pub(super) fn find_by_name(target: &str) -> Option<usize> {
    ALL_GLASSES.iter().position(|g| g.name == target)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SortKey {
    Name,
    Nd,
    Vd,
}

#[derive(Clone, Copy)]
struct BrowserState {
    sort: SortKey,
    asc: bool,
    abbe: bool,
    foundry: Foundry,
}

impl Default for BrowserState {
    fn default() -> Self {
        Self {
            sort: SortKey::Name,
            asc: true,
            abbe: false,
            foundry: Foundry::All,
        }
    }
}

pub(super) fn index(glass: usize, nm: f64) -> f64 {
    let l2 = (nm / 1000.).powi(2);
    let [a, b, c, d, e, f] = ALL_GLASSES[glass].coeffs;
    (1. + l2 * (a / (l2 - b) + c / (l2 - d) + e / (l2 - f))).sqrt()
}

/// Birch & Downs (1993) updated Edlén formulation for dry air index at
/// wavelength `nm`, `temp_c` (°C), and atmospheric `pressure_kpa` (kPa).
pub(super) fn edlen_air_index(nm: f64, temp_c: f64, pressure_kpa: f64) -> f64 {
    let sigma2 = (1000.0 / nm.clamp(200.0, 2000.0)).powi(2);
    let ns_minus_1 = 1e-8 * (8342.54 + 2406147.0 / (130.0 - sigma2) + 15998.0 / (38.9 - sigma2));
    let p_pa = pressure_kpa * 1000.0;
    let num = p_pa * (1.0 + 1e-8 * (0.601 - 0.00972 * temp_c) * p_pa);
    let den = 96095.43 * (1.0 + 0.003661 * temp_c);
    1.0 + ns_minus_1 * (num / den)
}

pub(super) fn air_relative_factor(nm: f64, temp_c: f64, pressure_kpa: f64) -> f64 {
    if (temp_c - 20.0).abs() < 1e-6 && (pressure_kpa - 101.325).abs() < 1e-6 {
        return 1.0;
    }
    edlen_air_index(nm, 20.0, 101.325) / edlen_air_index(nm, temp_c, pressure_kpa)
}

pub(super) fn nd_vd(glass: usize) -> (f64, f64) {
    let nd = index(glass, 587.56);
    let vd = (nd - 1.) / (index(glass, 486.13) - index(glass, 656.27));
    (nd, vd)
}

pub(super) fn filter_and_sort(
    needle: &str,
    models: bool,
    foundry_filter: Foundry,
    sort: SortKey,
    asc: bool,
) -> Vec<usize> {
    let needle = needle.trim().to_ascii_lowercase();
    let entries = &*ALL_GLASSES;
    let mut rows: Vec<usize> = (0..entries.len())
        .filter(|&i| {
            let model = matches!(i, AGED | CUSTOM);
            let f_ok = if model {
                models && foundry_filter == Foundry::All
            } else {
                foundry_filter.matches(entries[i].foundry)
            };
            (models || !model)
                && f_ok
                && (needle.is_empty() || entries[i].name.to_ascii_lowercase().contains(&needle))
        })
        .collect();
    rows.sort_by(|&a, &b| {
        let model_a = matches!(a, AGED | CUSTOM);
        let model_b = matches!(b, AGED | CUSTOM);
        if sort != SortKey::Name && model_a != model_b {
            return model_a.cmp(&model_b);
        }
        let ord = match sort {
            SortKey::Name => entries[a].name.cmp(entries[b].name),
            SortKey::Nd => nd_vd(a).0.total_cmp(&nd_vd(b).0),
            SortKey::Vd => nd_vd(a).1.total_cmp(&nd_vd(b).1),
        };
        let ord = if model_a && model_b && sort != SortKey::Name {
            entries[a].name.cmp(entries[b].name)
        } else if asc {
            ord
        } else {
            ord.reverse()
        };
        ord.then_with(|| a.cmp(&b))
    });
    rows
}

pub(super) fn select(ui: &mut Ui, glass: &mut usize, models: bool, label: &str) {
    let name_id = ui.weak(label).id;
    let id = ui.make_persistent_id("glass-query");
    let state_id = ui.make_persistent_id("glass-browser-state");
    let current_label = if matches!(*glass, AGED | CUSTOM) {
        name(*glass).to_owned()
    } else {
        format!("{} · {}", name(*glass), foundry(*glass))
    };
    egui::ComboBox::from_id_salt("glass")
        .width(ui.available_width().max(280.))
        .height(410.)
        .selected_text(current_label)
        .show_ui(ui, |ui| {
            let mut query = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
            let mut state = ui
                .data(|d| d.get_temp::<BrowserState>(state_id))
                .unwrap_or_default();
            let mut picked = None;
            let mut enter_pick = false;
            ui.horizontal(|ui| {
                let search = ui
                    .add(
                        egui::TextEdit::singleline(&mut query)
                            .hint_text("Search glass · BK7, F2, LaK, S-FPL…")
                            .desired_width((ui.available_width() - 96.).max(110.)),
                    )
                    .labelled_by(name_id);
                if query.is_empty() && !ui.ctx().text_edit_focused() {
                    search.request_focus();
                }
                if !query.is_empty() && ui.button("×").on_hover_text("Clear glass search").clicked()
                {
                    query.clear();
                }
                ui.toggle_value(&mut state.abbe, "Abbe map")
                    .on_hover_text("Plot n_d vs ν_d diagram");
                enter_pick = search.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            });
            ui.horizontal_wrapped(|ui| {
                for f in [Foundry::All, Foundry::Schott, Foundry::Ohara, Foundry::Cdgm] {
                    ui.selectable_value(&mut state.foundry, f, f.label());
                }
            });
            let list = filter_and_sort(&query, models, state.foundry, state.sort, state.asc);
            if enter_pick {
                picked = list.first().copied();
            }
            if state.abbe
                && let Some(hit) = abbe_map(ui, &list, *glass)
            {
                picked = Some(hit);
            }
            ui.horizontal(|ui| {
                for (key, label, width) in [
                    (SortKey::Name, "Glass", 122.),
                    (SortKey::Nd, "n_d", 64.),
                    (SortKey::Vd, "ν_d", 54.),
                ] {
                    let active = state.sort == key;
                    let arrow = if active {
                        if state.asc { " ▲" } else { " ▼" }
                    } else {
                        ""
                    };
                    if ui
                        .add_sized(
                            vec2(width, 20.),
                            egui::Button::selectable(active, format!("{label}{arrow}")),
                        )
                        .clicked()
                    {
                        if active {
                            state.asc = !state.asc;
                        } else {
                            state.sort = key;
                            state.asc = key == SortKey::Name;
                        }
                    }
                }
            });
            ui.separator();
            if let Some(hit) = picked {
                *glass = hit;
                query.clear();
                ui.data_mut(|d| {
                    d.insert_temp(id, query);
                    d.insert_temp(state_id, state);
                });
                ui.close();
                return;
            }
            if list.is_empty() {
                ui.weak("No matching glass");
            } else {
                egui::ScrollArea::vertical()
                    .id_salt("glass_rows")
                    .max_height(if state.abbe { 140. } else { 295. })
                    .show(ui, |ui| {
                        for &i in &list {
                            let glass_name = name(i);
                            let model = matches!(i, AGED | CUSTOM);
                            let label = if model {
                                glass_name.to_owned()
                            } else {
                                let (nd, vd) = nd_vd(i);
                                format!("{glass_name:<13}  {nd:.5}  {vd:5.1}")
                            };
                            if ui
                                .selectable_value(glass, i, egui::RichText::new(label).monospace())
                                .on_hover_text(format!(
                                    "{glass_name} · {} · refractive index at d · Abbe number",
                                    foundry(i)
                                ))
                                .clicked()
                            {
                                query.clear();
                                ui.close();
                            }
                        }
                    });
            }
            ui.data_mut(|d| {
                d.insert_temp(id, query);
                d.insert_temp(state_id, state);
            });
        })
        .response
        .labelled_by(name_id);
}

fn abbe_map(ui: &mut Ui, filtered: &[usize], current: usize) -> Option<usize> {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width().max(240.), 165.), Sense::click());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 5., view::plot_bg(ui));
    let plot = Rect::from_min_max(rect.min + vec2(32., 10.), rect.max - vec2(10., 22.));
    let grid = view::plot_grid(ui);
    let label_color = ui.visuals().weak_text_color();
    let to_pos = |nd: f64, vd: f64| -> Pos2 {
        let tx = ((95. - vd) / (95. - 18.)).clamp(0., 1.) as f32;
        let ty = ((2.08 - nd) / (2.08 - 1.42)).clamp(0., 1.) as f32;
        Pos2::new(
            plot.left() + tx * plot.width(),
            plot.top() + ty * plot.height(),
        )
    };
    for vd in [80., 60., 40., 20.] {
        let x = to_pos(1.5, vd).x;
        p.vline(x, plot.y_range(), (1., grid));
        p.text(
            Pos2::new(x, plot.bottom() + 2.),
            egui::Align2::CENTER_TOP,
            format!("{vd:.0}"),
            egui::FontId::monospace(9.5),
            label_color,
        );
    }
    for nd in [1.5, 1.7, 1.9] {
        let y = to_pos(nd, 50.).y;
        p.hline(plot.x_range(), y, (1., grid));
        p.text(
            Pos2::new(plot.left() - 4., y),
            egui::Align2::RIGHT_CENTER,
            format!("{nd:.1}"),
            egui::FontId::monospace(9.5),
            label_color,
        );
    }
    p.text(
        Pos2::new(plot.center().x, rect.bottom() - 2.),
        egui::Align2::CENTER_BOTTOM,
        "ν_d (crown ←  → flint)",
        egui::FontId::proportional(9.5),
        label_color,
    );

    let mut nearest: Option<(usize, f32, Pos2, f64, f64)> = None;
    let pointer = response
        .hover_pos()
        .or_else(|| response.interact_pointer_pos());
    let sel_color = accent(ui);
    for &i in filtered {
        if matches!(i, AGED | CUSTOM) {
            continue;
        }
        let (nd, vd) = nd_vd(i);
        let pos = to_pos(nd, vd);
        let selected = i == current;
        let dot_tint = match foundry(i) {
            "OHARA" => Color32::from_rgb(76, 196, 152),
            "CDGM" => Color32::from_rgb(232, 168, 72),
            _ => Color32::from_rgb(75, 165, 245),
        };
        let dot_color = view::trace_color(ui, dot_tint);
        p.circle_filled(
            pos,
            if selected { 4.2 } else { 2.4 },
            if selected { sel_color } else { dot_color },
        );
        if let Some(cur) = pointer {
            let d = cur.distance(pos);
            if d < 14. && nearest.is_none_or(|(_, best, _, _, _)| d < best) {
                nearest = Some((i, d, pos, nd, vd));
            }
        }
    }
    if let Some((hit, _, pos, nd, vd)) = nearest {
        p.circle_stroke(pos, 6., egui::Stroke::new(1.5, sel_color));
        let tip = format!(
            "{} ({})\nn_d = {nd:.5} · ν_d = {vd:.1}",
            name(hit),
            foundry(hit)
        );
        response.clone().on_hover_text_at_pointer(tip);
        if response.clicked() {
            return Some(hit);
        }
    }
    None
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_has_normal_visible_dispersion_and_stable_material_ids() {
        assert_eq!(BASE_GLASSES.len(), 149);
        assert!(len() >= 550, "expected imported glasses, got {}", len());
        assert_eq!(name(0), "N-BK7");
        assert_eq!(name(1), "N-SF11");
        assert_eq!(name(2), "Fused silica");
        for i in 0..len() {
            if matches!(i, AGED | CUSTOM) {
                continue;
            }
            let mut last = 3.;
            for lambda in (380..=780).step_by(5) {
                let n = index(i, lambda as f64);
                assert!(n > 1. && n < last, "{} ({i}) at {lambda} nm: {n}", name(i));
                last = n;
            }
        }
    }

    #[test]
    fn catalog_sort_and_filter_handle_name_nd_and_vd() {
        let bk7 = filter_and_sort("n-bk7", false, Foundry::All, SortKey::Name, true);
        assert_eq!(bk7.first().copied(), Some(0));
        assert!(
            bk7.iter()
                .all(|&i| name(i).to_ascii_lowercase().contains("n-bk7"))
        );

        let ohara = filter_and_sort("", false, Foundry::Ohara, SortKey::Name, true);
        assert!(!ohara.is_empty());
        assert!(ohara.iter().all(|&i| foundry(i) == "OHARA"));

        let by_nd = filter_and_sort("", false, Foundry::All, SortKey::Nd, true);
        assert!(!by_nd.contains(&AGED) && !by_nd.contains(&CUSTOM));
        for pair in by_nd.windows(2) {
            assert!(nd_vd(pair[0]).0 <= nd_vd(pair[1]).0 + 1e-12);
        }

        let by_vd_desc = filter_and_sort("", true, Foundry::All, SortKey::Vd, false);
        let n = by_vd_desc.len();
        assert_eq!(&by_vd_desc[n - 2..], &[AGED, CUSTOM]);
        for pair in by_vd_desc[..n - 2].windows(2) {
            assert!(nd_vd(pair[0]).1 + 1e-12 >= nd_vd(pair[1]).1);
        }
    }

    #[test]
    fn edlen_air_matches_standard_stp_and_responds_to_temperature_and_pressure() {
        let n_stp = edlen_air_index(587.56, 20.0, 101.325);
        assert!((n_stp - 1.000272).abs() < 5e-6, "n_stp={n_stp}");
        let n_hot = edlen_air_index(587.56, 80.0, 101.325);
        let n_vacuum = edlen_air_index(587.56, 20.0, 10.0);
        assert!(n_hot < n_stp && n_vacuum < n_stp);
        assert_eq!(air_relative_factor(587.56, 20.0, 101.325), 1.0);
        assert!(air_relative_factor(587.56, 80.0, 101.325) > 1.0);
    }
}
