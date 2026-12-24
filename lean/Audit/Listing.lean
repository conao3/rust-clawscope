import Clawscope
import Leanassay

set_option assay.failOnHole true
set_option assay.samples 300

#assay Clawscope.precedes using Clawscope.precedes_iff

#assay Clawscope.hasStatus Clawscope.takeLimit Clawscope.select Clawscope.rowOf Clawscope.listRows using
  Clawscope.select_perm Clawscope.select_sorted Clawscope.select_limit Clawscope.listRows_eq
