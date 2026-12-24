import Clawscope
import Leanassay

set_option assay.failOnHole true
set_option assay.samples 300

#assay Clawscope.isPlausible Clawscope.statusOfAge using
  Clawscope.isPlausible_iff Clawscope.active_iff
